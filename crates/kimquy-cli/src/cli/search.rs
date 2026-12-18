//! The `search` command.

use std::path::Path;

use kimquy_search::{HitKind, Search, SearchIndex};

use super::args::SearchArgs;

pub fn search(store: &Path, args: SearchArgs) -> Result<(), String> {
  let SearchArgs {
    query,
    catalog,
    license,
    lang,
    media_type,
    catalogs,
    limit,
  } = args;
  let index = SearchIndex::open_read_only(&store.join(kimquy_node::SEARCH_FOLDER))
    .map_err(|e| e.to_string())?;
  let search = Search {
    text: query.join(" "),
    catalog,
    license,
    language: lang,
    media_type,
    catalogs,
    limit,
    ..Search::default()
  };
  for hit in index.search(&search).map_err(|e| e.to_string())? {
    match hit.kind {
      HitKind::File { path, size, .. } => {
        println!(
          "{}  [{}]  {} bytes  {}  (catalog {})",
          hit.title, hit.license, size, path, hit.catalog
        )
      }
      HitKind::Catalog { catalog_id } => {
        println!("{}  [{}]  catalog {catalog_id}", hit.title, hit.license)
      }
    }
  }
  Ok(())
}
