//! BitTorrent source for Kimquy.
//!
//! Implements the external source contract of `kimquy-sources` for `btih`
//! identifiers with `librqbit`: an infohash in hexadecimal, followed by
//! `/` and the file's path inside the torrent when the torrent holds more
//! than one file. The client starts on first use, finds peers through the
//! Mainline DHT and the torrent's trackers, downloads only the pieces of
//! the requested range, and removes the torrent when the range is read, so
//! a node never seeds what it did not choose. Every piece is checked
//! against the torrent's SHA-1 hashes, and shared verification checks the
//! bytes again against the layout record. Relay-fronted nodes never use it.
//! See `docs/design.md`, section 6.

use std::io::{self, Write};
use std::net::SocketAddr;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use kimquy_sources::{Source, SourceError};
use librqbit::api::TorrentIdOrHash;
use librqbit::{
  AddTorrent, AddTorrentOptions, AddTorrentResponse, ManagedTorrent, Session, SessionOptions,
};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::runtime::Handle;
use tokio::sync::{Mutex, OnceCell};

/// How long finding peers and the torrent's metadata may take.
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(120);

/// How long the swarm may go without delivering the next bytes of a range.
const STALL: Duration = Duration::from_secs(120);

/// How the BitTorrent client reaches peers.
#[derive(Debug, Clone)]
pub struct BitTorrentOptions {
  /// Where downloaded pieces are kept until their range is read.
  pub folder: PathBuf,
  /// Whether peers are found through the Mainline DHT.
  pub dht: bool,
  /// Peers to ask first for every torrent, besides those the DHT and the
  /// trackers name.
  pub peers: Vec<SocketAddr>,
}

/// Reads files from BitTorrent swarms.
pub struct BitTorrentSource {
  options: BitTorrentOptions,
  runtime: Handle,
  session: OnceCell<Arc<Session>>,
  /// One torrent is open at a time, so a read never removes a torrent
  /// another read is using.
  reading: Mutex<()>,
}

/// An infohash, and the path of a file inside the torrent when it names one.
struct Identifier {
  infohash: String,
  path: Option<String>,
}

fn identifier(text: &str) -> Result<Identifier, SourceError> {
  let (infohash, path) = match text.split_once('/') {
    Some((hash, path)) if !path.is_empty() => (hash, Some(path.to_string())),
    Some(_) => return Err(SourceError::Identifier(text.into())),
    None => (text, None),
  };
  if infohash.len() != 40 || !infohash.bytes().all(|b| b.is_ascii_hexdigit()) {
    return Err(SourceError::Identifier(text.into()));
  }
  Ok(Identifier {
    infohash: infohash.to_ascii_lowercase(),
    path,
  })
}

fn unavailable(e: impl std::fmt::Display) -> SourceError {
  SourceError::Unavailable(e.to_string())
}

impl BitTorrentSource {
  /// A source that starts its client on `runtime` when first used. Its
  /// methods block, so they are called from blocking threads.
  pub fn new(options: BitTorrentOptions, runtime: Handle) -> Self {
    Self {
      options,
      runtime,
      session: OnceCell::new(),
      reading: Mutex::new(()),
    }
  }

  async fn session(&self) -> Result<&Arc<Session>, SourceError> {
    self
      .session
      .get_or_try_init(|| async {
        std::fs::create_dir_all(&self.options.folder)?;
        let options = SessionOptions {
          dht: self.options.dht.then(Default::default),
          persistence: None,
          listen: None,
          disable_local_service_discovery: true,
          ..Default::default()
        };
        Session::new_with_opts(self.options.folder.clone(), options)
          .await
          .map_err(unavailable)
      })
      .await
  }

  fn add_options(&self) -> AddTorrentOptions {
    AddTorrentOptions {
      overwrite: true,
      initial_peers: (!self.options.peers.is_empty()).then(|| self.options.peers.clone()),
      ..Default::default()
    }
  }

  /// The torrent's metadata file and the index and length of the file the
  /// identifier names.
  async fn resolve(&self, id: &Identifier) -> Result<(Vec<u8>, usize, u64), SourceError> {
    let session = self.session().await?;
    let magnet = format!("magnet:?xt=urn:btih:{}", id.infohash);
    let listed = tokio::time::timeout(
      RESOLVE_TIMEOUT,
      session.add_torrent(
        AddTorrent::from_url(magnet),
        Some(AddTorrentOptions {
          list_only: true,
          ..self.add_options()
        }),
      ),
    )
    .await
    .map_err(|_| unavailable("no peer sent the torrent's metadata in time"))?
    .map_err(unavailable)?;
    let AddTorrentResponse::ListOnly(listed) = listed else {
      return Err(unavailable("the torrent is already open"));
    };
    let mut found = None;
    let mut files = 0;
    for (index, file) in listed.info.iter_file_details().enumerate() {
      if file.attrs().padding {
        continue;
      }
      files += 1;
      let path = file.filename.to_vec().join("/");
      let matches = match &id.path {
        Some(wanted) => &path == wanted,
        None => true,
      };
      if matches {
        found = Some((index, file.len));
      }
    }
    match (found, &id.path, files) {
      (Some((index, len)), Some(_), _) | (Some((index, len)), None, 1) => {
        Ok((listed.torrent_bytes.to_vec(), index, len))
      }
      (_, None, _) => Err(unavailable(
        "the torrent holds several files; the identifier names none",
      )),
      _ => Err(unavailable("the torrent holds no file at that path")),
    }
  }

  async fn read_range(
    &self,
    id: &Identifier,
    range: Range<u64>,
    out: &mut dyn Write,
  ) -> Result<(), SourceError> {
    let _one_at_a_time = self.reading.lock().await;
    let (torrent, index, len) = self.resolve(id).await?;
    if range.end > len {
      return Err(SourceError::Mismatch);
    }
    let session = self.session().await?;
    let added = session
      .add_torrent(
        AddTorrent::from_bytes(torrent),
        Some(AddTorrentOptions {
          only_files: Some(vec![index]),
          output_folder: Some(
            self
              .options
              .folder
              .join(&id.infohash)
              .to_string_lossy()
              .into_owned(),
          ),
          ..self.add_options()
        }),
      )
      .await
      .map_err(unavailable)?;
    let Some(handle) = added.into_handle() else {
      return Err(unavailable("the torrent did not start"));
    };
    let result = stream_range(&handle, index, range, out).await;
    let _ = session.delete(TorrentIdOrHash::Id(handle.id()), true).await;
    let _ = std::fs::remove_dir_all(self.options.folder.join(&id.infohash));
    result
  }
}

/// Copies `range` of file `index` of the torrent to `out`, as its pieces
/// arrive and pass their hash checks.
async fn stream_range(
  handle: &Arc<ManagedTorrent>,
  index: usize,
  range: Range<u64>,
  out: &mut dyn Write,
) -> Result<(), SourceError> {
  tokio::time::timeout(RESOLVE_TIMEOUT, handle.wait_until_initialized())
    .await
    .map_err(|_| unavailable("the torrent did not start in time"))?
    .map_err(unavailable)?;
  let mut stream = Arc::clone(handle)
    .stream(index)
    .await
    .map_err(unavailable)?;
  stream
    .seek(io::SeekFrom::Start(range.start))
    .await
    .map_err(unavailable)?;
  let mut left = range.end - range.start;
  let mut buffer = vec![0; 1 << 16];
  while left > 0 {
    let want = buffer
      .len()
      .min(usize::try_from(left).unwrap_or(usize::MAX));
    let n = tokio::time::timeout(STALL, stream.read(&mut buffer[..want]))
      .await
      .map_err(|_| unavailable("the swarm stalled"))?
      .map_err(unavailable)?;
    if n == 0 {
      return Err(unavailable("the torrent's file ended before the range"));
    }
    out.write_all(&buffer[..n])?;
    left -= n as u64;
  }
  Ok(())
}

impl Source for BitTorrentSource {
  fn name(&self) -> &str {
    "bittorrent"
  }

  fn schemes(&self) -> Vec<&str> {
    vec!["btih"]
  }

  fn exposes_address(&self) -> bool {
    true
  }

  fn supports_ranges(&self) -> bool {
    true
  }

  fn length(&self, identifier_text: &str) -> Result<u64, SourceError> {
    let id = identifier(identifier_text)?;
    self.runtime.block_on(async {
      let _one_at_a_time = self.reading.lock().await;
      let (_, _, len) = self.resolve(&id).await?;
      Ok(len)
    })
  }

  fn read(
    &self,
    identifier_text: &str,
    range: Range<u64>,
    out: &mut dyn Write,
  ) -> Result<(), SourceError> {
    if range.is_empty() {
      return Ok(());
    }
    let id = identifier(identifier_text)?;
    self.runtime.block_on(self.read_range(&id, range, out))
  }
}
