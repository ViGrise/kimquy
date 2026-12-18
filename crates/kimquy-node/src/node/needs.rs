//! Catalogs that need holders: the catalogs the node follows and those the
//! directories it follows list, with fewer holders than shards per group.

use std::collections::BTreeMap;

use kimquy_catalog::{CatalogHead, CatalogId, CatalogKind, DirectoryEntry, Header};
use kimquy_erasure::CodingParams;

use super::{Node, now};
use crate::{NodeError, lock};

/// Seconds a holder must have passed this node's audits without losing
/// standing to count as established.
pub const ESTABLISHED_AFTER: u64 = 7 * 24 * 60 * 60;

/// A catalog with fewer holders than shards per group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Need {
  /// The catalog.
  pub catalog: CatalogId,
  /// Its name.
  pub name: String,
  /// Holders with a current record that give it space.
  pub holders: u32,
  /// Of those, the holders that have passed this node's audits for at
  /// least [`ESTABLISHED_AFTER`].
  pub established: u32,
  /// Shards per group of its default coding: the holders it needs.
  pub needed: u32,
}

impl Node {
  /// The catalogs this node follows and those its directories list that
  /// have fewer holders than shards per group, most in need first. Holder
  /// counts come from the DHT; a catalog whose header the node cannot find
  /// is left out.
  pub async fn needs(&self) -> Result<Vec<Need>, NodeError> {
    let mut candidates: BTreeMap<CatalogId, Option<String>> = BTreeMap::new();
    for catalog in self.config.subscriptions() {
      let Some(head) = self.catalogs.head(&catalog)? else {
        candidates.insert(catalog, None);
        continue;
      };
      let header = head.verify()?.0.header;
      match header.kind {
        CatalogKind::Content => {
          candidates.insert(catalog, Some(header.name));
        }
        CatalogKind::Directory => {
          if let Some((_, view)) = self.catalogs.view::<DirectoryEntry>(&catalog)? {
            for (_, listed) in view.iter() {
              candidates
                .entry(listed.entry.catalog)
                .or_insert_with(|| Some(listed.entry.name.clone()));
            }
          }
        }
        CatalogKind::Blocklist => {}
      }
    }
    let mut needs = Vec::new();
    for (catalog, name) in candidates {
      let Some(header) = self.header(catalog).await? else {
        continue;
      };
      if header.kind != CatalogKind::Content {
        continue;
      }
      let needed = header
        .defaults
        .coding
        .unwrap_or_else(CodingParams::default)
        .total() as u32;
      let records = self.network.dht().holders(catalog.0).await;
      let giving: Vec<_> = records.iter().filter(|r| r.capacity > 0).collect();
      let holders = giving.len() as u32;
      if holders >= needed {
        continue;
      }
      let established = {
        let standing = lock(&self.standing);
        giving
          .iter()
          .filter(|r| {
            standing
              .proven_since(&r.public_key)
              .is_some_and(|since| now().saturating_sub(since) >= ESTABLISHED_AFTER)
          })
          .count() as u32
      };
      needs.push(Need {
        catalog,
        name: name.unwrap_or(header.name),
        holders,
        established,
        needed,
      });
    }
    needs.sort_by_key(|n| std::cmp::Reverse(n.needed.saturating_sub(n.holders)));
    Ok(needs)
  }

  /// The verified current header of `catalog`, from the kept head or the DHT.
  async fn header(&self, catalog: CatalogId) -> Result<Option<Header>, NodeError> {
    let head = match self.catalogs.head(&catalog)? {
      Some(head) => head,
      None => match self.network.dht().head(catalog.0).await {
        Ok(Some(bytes)) => match CatalogHead::decode(&bytes) {
          Ok(head) => head,
          Err(_) => return Ok(None),
        },
        _ => return Ok(None),
      },
    };
    Ok(head.verify().ok().map(|(verified, _)| verified.header))
  }
}
