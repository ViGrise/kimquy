//! The BitTorrent source: reading ranges of `btih` sources.

use std::io::{self, Write};
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use kimquy_sources::{Source, SourceError};

use crate::identifier::{Identifier, identifier};
use librqbit::api::TorrentIdOrHash;
use librqbit::{AddTorrent, AddTorrentOptions, AddTorrentResponse, ManagedTorrent, Session};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::Mutex;

use crate::client::{BitTorrentClient, unavailable};

/// How long finding peers and the torrent's metadata may take.
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(120);

/// How long the swarm may go without delivering the next bytes of a range.
const STALL: Duration = Duration::from_secs(120);

/// Reads files from BitTorrent swarms.
pub struct BitTorrentSource {
  client: Arc<BitTorrentClient>,
  /// One torrent is open at a time, so a read never removes a torrent
  /// another read is using.
  reading: Mutex<()>,
}

impl BitTorrentSource {
  /// A source that reads through `client`. Its methods block, so they are
  /// called from blocking threads.
  pub fn new(client: Arc<BitTorrentClient>) -> Self {
    Self {
      client,
      reading: Mutex::new(()),
    }
  }

  async fn session(&self) -> Result<&Arc<Session>, SourceError> {
    self.client.session().await
  }

  fn add_options(&self) -> AddTorrentOptions {
    AddTorrentOptions {
      overwrite: true,
      initial_peers: (!self.client.options.peers.is_empty())
        .then(|| self.client.options.peers.clone()),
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
              .client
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
    let _ = std::fs::remove_dir_all(self.client.options.folder.join(&id.infohash));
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
    self.client.runtime.block_on(async {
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
    self
      .client
      .runtime
      .block_on(self.read_range(&id, range, out))
  }
}
