//! The folders and files a mount shows: one folder per catalog, holding its
//! files under the paths of their records.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use kimquy_catalog::{CatalogId, Record};

/// The node of the mount's root folder.
pub(super) const ROOT: u64 = 1;

/// Longest file name most file systems take, in bytes.
const MAX_NAME: usize = 255;

/// A file of the mount.
#[derive(Debug)]
pub(super) struct MountedFile {
  pub(super) catalog: CatalogId,
  pub(super) record: Record,
}

/// What a node of the tree is.
#[derive(Debug, Clone)]
pub(super) enum Kind {
  Folder(BTreeMap<String, u64>),
  File(Arc<MountedFile>),
}

#[derive(Debug)]
pub(super) struct Entry {
  pub(super) parent: u64,
  pub(super) kind: Kind,
  /// When the file was published, or the newest file of the folder, in
  /// seconds since the Unix epoch.
  pub(super) time: u64,
}

/// The tree of a mount. A node keeps its number while its path and content
/// stay the same.
#[derive(Debug)]
pub(super) struct Tree {
  nodes: HashMap<u64, Entry>,
}

impl Tree {
  pub(super) fn new() -> Self {
    let root = Entry {
      parent: ROOT,
      kind: Kind::Folder(BTreeMap::new()),
      time: 0,
    };
    Self {
      nodes: HashMap::from([(ROOT, root)]),
    }
  }

  pub(super) fn get(&self, node: u64) -> Option<&Entry> {
    self.nodes.get(&node)
  }

  pub(super) fn files(&self) -> impl Iterator<Item = &Arc<MountedFile>> {
    self.nodes.values().filter_map(|entry| match &entry.kind {
      Kind::File(file) => Some(file),
      Kind::Folder(_) => None,
    })
  }

  /// The child `name` of folder `parent`.
  pub(super) fn child(&self, parent: u64, name: &str) -> Option<u64> {
    match &self.get(parent)?.kind {
      Kind::Folder(children) => children.get(name).copied(),
      Kind::File(_) => None,
    }
  }

  /// Adds the folder of `catalog`, called `name`, with `records`. Of several
  /// records with one path, the newest gets the path, and the name of each
  /// other one carries the start of its ContentID.
  pub(super) fn add_catalog(&mut self, catalog: CatalogId, name: &str, mut records: Vec<Record>) {
    let id = catalog.to_string();
    let name = safe_name(name);
    let name = if self.child(ROOT, &name).is_some() {
      marked(&name, &id)
    } else {
      name
    };
    let top = self.add_folder(ROOT, &name);
    records.sort_by(|a, b| {
      b.time
        .cmp(&a.time)
        .then_with(|| a.content_id.0.cmp(&b.content_id.0))
    });
    for record in records {
      self.add_file(top, catalog, record);
    }
  }

  fn add_file(&mut self, top: u64, catalog: CatalogId, record: Record) {
    let mut parent = top;
    let path = record.path.clone();
    let mut parts: Vec<&str> = path.split('/').collect();
    let Some(name) = parts.pop() else {
      return;
    };
    for part in parts {
      let existing = self.child(parent, part);
      parent = match existing.and_then(|node| self.get(node).map(|entry| (node, entry))) {
        Some((node, entry)) if matches!(entry.kind, Kind::Folder(_)) => node,
        // Another record is a file where this one has a folder.
        Some(_) => self.add_folder(parent, &format!("{part} (folder)")),
        None => self.add_folder(parent, part),
      };
    }
    let content = record.content_id.to_string();
    let name = if self.child(parent, name).is_some() {
      marked(name, &content)
    } else {
      name.to_string()
    };
    let node = number(&[&parent.to_string(), &name, &content]);
    let time = record.time;
    self.nodes.insert(
      node,
      Entry {
        parent,
        kind: Kind::File(Arc::new(MountedFile { catalog, record })),
        time,
      },
    );
    self.attach(parent, name, node);
    let mut folder = parent;
    while let Some(entry) = self.nodes.get_mut(&folder) {
      entry.time = entry.time.max(time);
      if folder == ROOT {
        break;
      }
      folder = entry.parent;
    }
  }

  fn add_folder(&mut self, parent: u64, name: &str) -> u64 {
    if let Some(node) = self.child(parent, name) {
      return node;
    }
    let node = number(&[&parent.to_string(), name]);
    self.nodes.insert(
      node,
      Entry {
        parent,
        kind: Kind::Folder(BTreeMap::new()),
        time: 0,
      },
    );
    self.attach(parent, name.to_string(), node);
    node
  }

  fn attach(&mut self, parent: u64, name: String, node: u64) {
    if let Some(Entry {
      kind: Kind::Folder(children),
      ..
    }) = self.nodes.get_mut(&parent)
    {
      children.insert(name, node);
    }
  }
}

/// A node number from what names the node; never 0 or the root's.
fn number(parts: &[&str]) -> u64 {
  let mut hasher = blake3::Hasher::new();
  for part in parts {
    hasher.update(&(part.len() as u64).to_le_bytes());
    hasher.update(part.as_bytes());
  }
  let mut first = [0; 8];
  hasher.finalize_xof().fill(&mut first);
  u64::from_le_bytes(first).max(ROOT + 1)
}

/// `name` with the start of `id` before its extension.
fn marked(name: &str, id: &str) -> String {
  let mark = format!(" ({})", &id[..8]);
  match name.rsplit_once('.') {
    Some((stem, extension)) if !stem.is_empty() => {
      let stem = cut(
        stem,
        MAX_NAME.saturating_sub(mark.len() + extension.len() + 1),
      );
      format!("{stem}{mark}.{extension}")
    }
    _ => format!("{}{mark}", cut(name, MAX_NAME - mark.len())),
  }
}

/// A catalog's name as one path component.
fn safe_name(name: &str) -> String {
  let clean: String = name
    .chars()
    .map(|c| if c == '/' || c.is_control() { '_' } else { c })
    .collect();
  let clean = clean.trim().trim_start_matches('.');
  if clean.is_empty() {
    return "catalog".into();
  }
  cut(clean, MAX_NAME).to_string()
}

fn cut(text: &str, longest: usize) -> &str {
  let mut end = longest.min(text.len());
  while !text.is_char_boundary(end) {
    end -= 1;
  }
  &text[..end]
}

#[cfg(test)]
mod tests {
  use std::collections::BTreeMap as Map;

  use kimquy_catalog::{License, PublisherParams};
  use kimquy_content::ContentId;
  use kimquy_erasure::LayoutId;

  use super::*;

  fn record(n: u8, path: &str, time: u64) -> Record {
    Record {
      content_id: ContentId([n; 32]),
      layout_id: LayoutId([n; 32]),
      size: 1,
      media_type: "text/plain".into(),
      path: path.into(),
      title: path.into(),
      authors: vec![],
      date: None,
      language: None,
      description: None,
      identifiers: Map::new(),
      sources: vec![],
      license: License::Spdx("CC0-1.0".into()),
      attribution: None,
      replication: PublisherParams::default(),
      replaces: None,
      added: time,
      time,
      extensions: vec![],
    }
  }

  fn content(tree: &Tree, path: &str) -> Option<u8> {
    let node = path
      .split('/')
      .try_fold(ROOT, |parent, name| tree.child(parent, name))?;
    match &tree.get(node)?.kind {
      Kind::File(file) => Some(file.record.content_id.0[0]),
      Kind::Folder(_) => None,
    }
  }

  #[test]
  fn every_record_has_one_path_however_records_and_catalogs_clash() {
    let mut tree = Tree::new();
    tree.add_catalog(
      CatalogId([0xaa; 32]),
      "Thơ/ca",
      vec![
        record(1, "kieu.txt", 100),
        record(2, "kieu.txt", 200),
        record(3, "a", 300),
        record(4, "a/b.txt", 100),
      ],
    );
    tree.add_catalog(CatalogId([0xbb; 32]), "Thơ/ca", vec![record(5, "x", 1)]);

    assert_eq!(content(&tree, "Thơ_ca/kieu.txt"), Some(2), "the newest");
    assert_eq!(content(&tree, "Thơ_ca/kieu (01010101).txt"), Some(1));
    assert_eq!(content(&tree, "Thơ_ca/a"), Some(3));
    assert_eq!(content(&tree, "Thơ_ca/a (folder)/b.txt"), Some(4));
    assert_eq!(content(&tree, "Thơ_ca (bbbbbbbb)/x"), Some(5));
    assert_eq!(tree.files().count(), 5);
  }
}
