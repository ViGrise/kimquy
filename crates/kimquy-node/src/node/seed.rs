//! Seeding: the node seeds the torrent of each whole file it keeps for a
//! catalog with `bittorrent.seed`, when the file's record lists that
//! torrent, and stops seeding a file it no longer keeps or may not share.

use std::collections::HashMap;
use std::path::PathBuf;

use kimquy_bittorrent::Torrent;
use kimquy_catalog::{CatalogKind, Record};

use super::Node;
use crate::publish::torrent_file;
use crate::{NodeError, Scope};

impl Node {
  /// Brings the seeded torrents in line with the whole files and options.
  /// Returns how many torrents the node seeds; a torrent that fails to
  /// start is left for the next round.
  pub(super) async fn seed(&self) -> Result<usize, NodeError> {
    let mut wanted: HashMap<[u8; 20], (Torrent, PathBuf)> = HashMap::new();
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
        if self.blocklist.contains(&content)
          || !self.config.allows(catalog, &record.license)?
          || !self.config.seeds(Scope::File(Some(catalog), content))?
        {
          continue;
        }
        let listed: Vec<&str> = record
          .sources
          .iter()
          .filter(|s| s.scheme == "btih")
          .map(|s| s.id.as_str())
          .collect();
        let path = self
          .store
          .whole_file_path(content)
          .map_err(|e| NodeError::Unavailable(e.to_string()))?;
        let (Some(path), false) = (path, listed.is_empty()) else {
          continue;
        };
        let folder = self.folder.clone();
        let file = path.clone();
        let torrent = tokio::task::spawn_blocking(move || torrent_file(&folder, content, &file))
          .await
          .map_err(|e| NodeError::Unavailable(e.to_string()))??;
        if listed.contains(&torrent.btih().as_str()) {
          wanted.insert(torrent.infohash, (torrent, path));
        }
      }
    }
    for infohash in self.bittorrent.seeding() {
      if !wanted.contains_key(&infohash) {
        let _ = self.bittorrent.stop_seeding(infohash).await;
      }
    }
    let seeding = self.bittorrent.seeding();
    for (infohash, (torrent, path)) in &wanted {
      if !seeding.contains(infohash) {
        let _ = self.bittorrent.seed(torrent, path).await;
      }
    }
    Ok(self.bittorrent.seeding().len())
  }

  /// The address the node's BitTorrent client accepts peers on, once it
  /// seeds.
  pub fn bittorrent_addr(&self) -> Option<std::net::SocketAddr> {
    self.bittorrent.listen_addr()
  }
}
