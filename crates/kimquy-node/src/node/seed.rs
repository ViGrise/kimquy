//! Seeding: for a catalog with `bittorrent.seed`, the node seeds the
//! torrents its records list, from the whole files it keeps and from the
//! data shards it holds of other files, and stops when it no longer keeps
//! or may not share them. A file the node read from a swarm is seeded until
//! it gave back its share (`bittorrent.seed_ratio`, `bittorrent.seed_time`).

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kimquy_bittorrent::{BitTorrentClient, PieceReader, Share, Torrent};
use kimquy_catalog::{CatalogId, CatalogKind, Record};
use kimquy_content::{BlockSize, Codec, ContentId, replace_file};
use kimquy_erasure::{LayoutRecord, ShardId};
use kimquy_sources::SourceError;
use kimquy_store::Store;
use tokio::task::JoinSet;

use super::{Node, lock};
use crate::config::SourcePurpose;
use crate::publish::{TORRENTS_FOLDER, torrent_file};
use crate::{NodeError, Scope};

/// How long fetching one torrent from its swarm may take.
const FETCH_TIMEOUT: Duration = Duration::from_secs(60);

/// How many torrents are fetched at a time.
const FETCHES: usize = 8;

/// The file the node seeds a torrent from.
enum Kept {
  Whole(PathBuf),
  Pieces(BTreeSet<u32>, ContentId, usize),
}

impl Kept {
  fn share(&self) -> Share {
    match self {
      Self::Whole(_) => Share::Whole,
      Self::Pieces(held, ..) => Share::Pieces(held.clone()),
    }
  }
}

/// The data shards of a file the node holds, as pieces of its torrent.
struct DataShards {
  layout: Arc<LayoutRecord>,
  pieces: BTreeSet<u32>,
}

impl Node {
  /// Brings the seeded torrents in line with what the node keeps and its
  /// options. Returns how many torrents the node seeds; a torrent that
  /// fails to start is left for the next round.
  pub(super) async fn seed(&self) -> Result<usize, NodeError> {
    let bittorrent = self.bittorrent();
    let mut wanted: HashMap<[u8; 20], (Torrent, Kept)> = HashMap::new();
    // Torrents whose pieces the node holds, by infohash, with file lengths.
    let mut pieced: HashMap<String, (u64, BlockSize)> = HashMap::new();
    for catalog in self.held()? {
      let Some(head) = self.catalogs.head(&catalog)? else {
        continue;
      };
      if head.verify()?.0.header.kind != CatalogKind::Content {
        continue;
      }
      let Some((_, view)) = self.catalogs.view::<Record>(&catalog)? else {
        continue;
      };
      for (_, visible) in view.iter() {
        let record = &visible.entry;
        let content = record.content_id;
        let listed: Vec<String> = record
          .sources
          .iter()
          .filter(|s| s.scheme == "btih")
          .map(|s| s.id.to_ascii_lowercase())
          .collect();
        if listed.is_empty() {
          continue;
        }
        for btih in &listed {
          if let Some(given) = bittorrent.uploaded(btih) {
            self.reads.gave(&content, given);
          }
        }
        let scope = Scope::File(Some(catalog), content);
        let seeds = self.config().seeds(scope)?;
        let owes = self.owes_swarm(catalog, content)?;
        if self.blocklist.contains(&content)
          || !self.config().allows(catalog, &record.license)?
          || !(seeds || owes)
        {
          continue;
        }
        let path = self
          .store
          .whole_file_path(content)
          .map_err(|e| NodeError::Unavailable(e.to_string()))?;
        let original = || self.reads.original(&content);
        if let Some(path) = path.filter(|_| seeds).or_else(original) {
          let Some(piece_size) = self.piece_size(content)? else {
            continue;
          };
          let folder = self.folder.clone();
          let file = path.clone();
          let create = move || torrent_file(&folder, content, &file, piece_size);
          let torrent = tokio::task::spawn_blocking(create)
            .await
            .map_err(|e| NodeError::Unavailable(e.to_string()))?;
          // The file may be on a drive that is away; the others are seeded.
          let Ok(torrent) = torrent else {
            continue;
          };
          if listed.contains(&torrent.btih()) {
            self.transfers.names_torrent(torrent.infohash, content);
            wanted.insert(torrent.infohash, (torrent, Kept::Whole(path)));
          }
          continue;
        }
        let Some(DataShards { layout, pieces }) = self.held_pieces(content, seeds)? else {
          continue;
        };
        for btih in listed {
          // A path names one file of a torrent of several, whose pieces
          // need not start where the file's shards do.
          if btih.contains('/') {
            continue;
          }
          if let Some(torrent) = self.torrents.kept(&btih) {
            self.transfers.names_torrent(torrent.infohash, content);
            let data = layout.params().data();
            wanted
              .entry(torrent.infohash)
              .or_insert((torrent, Kept::Pieces(pieces.clone(), content, data)));
          }
          pieced.insert(btih, (layout.original_len(), layout.piece_size()));
        }
      }
    }
    self.torrents.fetch(&bittorrent, pieced);
    for (infohash, share) in bittorrent.seeding() {
      let same = wanted
        .get(&infohash)
        .is_some_and(|(_, kept)| kept.share() == share);
      if !same {
        let _ = bittorrent.stop_seeding(infohash).await;
      }
    }
    let seeding = bittorrent.seeding();
    self
      .transfers
      .keep_torrents(|infohash| wanted.contains_key(infohash));
    for (infohash, (torrent, kept)) in wanted {
      if seeding.contains_key(&infohash) {
        continue;
      }
      let _ = match kept {
        Kept::Whole(path) => bittorrent.seed(&torrent, &path).await,
        Kept::Pieces(held, content, data) => {
          let read = self.piece_reader(content, data);
          bittorrent.seed_pieces(&torrent, held, read).await
        }
      };
    }
    Ok(bittorrent.seeding().len())
  }

  /// Whether the node read `content` from a swarm, as it still may, and has
  /// not given back enough.
  fn owes_swarm(&self, catalog: CatalogId, content: ContentId) -> Result<bool, NodeError> {
    let reads = &self.reads;
    let (percent, seconds) = self.config().gives_back(catalog)?;
    let scope = Scope::File(Some(catalog), content);
    Ok(
      reads.owes(&content, percent, seconds)
        && self
          .config()
          .source_used("bittorrent", scope, SourcePurpose::Reading)?,
    )
  }

  /// Bytes of a piece of the torrent of `content`, whose layout the node's
  /// store or its reads hold.
  fn piece_size(&self, content: ContentId) -> Result<Option<BlockSize>, NodeError> {
    for store in [&*self.store, &**self.reads.store()] {
      let layout = store
        .layout(content)
        .map_err(|e| NodeError::Unavailable(e.to_string()))?;
      if let Some(layout) = layout {
        return Ok(Some(layout.piece_size()));
      }
    }
    Ok(None)
  }

  /// The pieces of the torrent of `content` that are data shards the node
  /// holds, with the file's layout; `None` when it holds none. Shards of the
  /// node's store count when `stored` is set, and those of its reads always.
  /// A file stored as it is has one piece in each data shard of its full
  /// groups.
  fn held_pieces(&self, content: ContentId, stored: bool) -> Result<Option<DataShards>, NodeError> {
    let store_error = |e: kimquy_store::StoreError| NodeError::Unavailable(e.to_string());
    let reads = Some(&**self.reads.store());
    let stores: Vec<&Store> = stored
      .then_some(&*self.store)
      .into_iter()
      .chain(reads)
      .collect();
    let mut layout = None;
    let mut shards = Vec::new();
    for store in stores {
      if let Some(known) = store.layout(content).map_err(store_error)? {
        layout = Some(known);
        shards.extend(store.shards_of(content).map_err(store_error)?);
      }
    }
    let Some(layout) = layout else {
      return Ok(None);
    };
    if !matches!(layout.codec(), Codec::None) {
      return Ok(None);
    }
    let data = layout.params().data();
    let full = layout.stored_len() / layout.shape().group_size();
    let pieces: BTreeSet<u32> = shards
      .into_iter()
      .filter(|id| usize::from(id.index) < data && u64::from(id.group) < full)
      .filter_map(|id| u32::try_from(id.group as usize * data + usize::from(id.index)).ok())
      .collect();
    Ok((!pieces.is_empty()).then_some(DataShards { layout, pieces }))
  }

  fn piece_reader(&self, content: ContentId, data: usize) -> PieceReader {
    let reads = Some(Arc::clone(self.reads.store()));
    let stores: Vec<Arc<Store>> = std::iter::once(Arc::clone(&self.store))
      .chain(reads)
      .collect();
    Arc::new(move |piece| {
      let piece = piece as usize;
      let id = ShardId {
        content_id: content,
        group: (piece / data) as u32,
        index: (piece % data) as u16,
      };
      for store in &stores {
        if let Some(shard) = store.get_shard(id).map_err(io::Error::other)? {
          return Ok(shard);
        }
      }
      Err(io::ErrorKind::NotFound.into())
    })
  }

  /// The address the node's BitTorrent client accepts peers on, once it
  /// seeds.
  pub fn bittorrent_addr(&self) -> Option<std::net::SocketAddr> {
    self.bittorrent().listen_addr()
  }
}

/// Torrents of files the node holds shards of. Only someone with the whole
/// file can compute its torrent, so the node fetches it from the swarm, in
/// the background, and keeps it by infohash.
pub(super) struct SwarmTorrents {
  folder: PathBuf,
  /// Torrents whose pieces are not the file's data shards.
  unfit: Arc<Mutex<HashSet<String>>>,
  /// The fetches that run; dropping them stops them.
  fetching: Mutex<JoinSet<()>>,
}

impl SwarmTorrents {
  pub(super) fn new(store_folder: &Path) -> Self {
    Self {
      folder: store_folder.join(TORRENTS_FOLDER).join("swarm"),
      unfit: Arc::default(),
      fetching: Mutex::default(),
    }
  }

  fn kept(&self, btih: &str) -> Option<Torrent> {
    let bytes = std::fs::read(self.folder.join(btih)).ok()?;
    Torrent::from_bytes(bytes).filter(|t| t.btih() == btih)
  }

  /// Fetches the torrents in `wanted` (file length and piece size by
  /// infohash) that the
  /// node lacks, unless earlier fetches still run, and drops the kept ones
  /// that are not in it.
  fn fetch(&self, client: &Arc<BitTorrentClient>, wanted: HashMap<String, (u64, BlockSize)>) {
    let mut fetching = lock(&self.fetching);
    while fetching.try_join_next().is_some() {}
    if !fetching.is_empty() {
      return;
    }
    for entry in std::fs::read_dir(&self.folder)
      .into_iter()
      .flatten()
      .flatten()
    {
      if !wanted.contains_key(&*entry.file_name().to_string_lossy()) {
        let _ = std::fs::remove_file(entry.path());
      }
    }
    let missing: VecDeque<(String, (u64, BlockSize))> = {
      let unfit = lock(&self.unfit);
      wanted
        .into_iter()
        .filter(|(btih, _)| !unfit.contains(btih) && self.kept(btih).is_none())
        .collect()
    };
    let workers = missing.len().min(FETCHES);
    let missing = Arc::new(Mutex::new(missing));
    for _ in 0..workers {
      let missing = Arc::clone(&missing);
      let unfit = Arc::clone(&self.unfit);
      let client = Arc::clone(client);
      let folder = self.folder.clone();
      fetching.spawn(async move {
        loop {
          let Some((btih, (length, piece_size))) = lock(&missing).pop_front() else {
            return;
          };
          match client
            .fetch_torrent(&btih, length, piece_size, FETCH_TIMEOUT)
            .await
          {
            Ok(torrent) => {
              let _ = replace_file(&folder.join(&btih), &torrent.bytes);
            }
            Err(SourceError::Mismatch) => {
              lock(&unfit).insert(btih);
            }
            // The next round asks the swarm again.
            Err(_) => {}
          }
        }
      });
    }
  }
}
