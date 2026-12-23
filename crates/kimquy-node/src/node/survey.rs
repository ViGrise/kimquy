//! What a node found out about the files of a catalog, part by part. Asking
//! every holder about every file takes hours in a large catalog, so a survey
//! goes over the files in batches, tells what it knows at any time, and
//! checks again first what it checked longest ago.
//!
//! Parts are ranges of ContentIDs. A ContentID is a hash, so the files of any
//! part are a random sample of the catalog.

use std::collections::BTreeMap;
use std::ops::Range;
use std::time::Instant;

use kimquy_content::ContentId;

use super::status::{CatalogStatus, FileStatus, MAX_LISTED, Spread};

/// Parts of a catalog: one for each value of the first 12 bits of a
/// ContentID.
const PARTS: usize = 1 << 12;

/// Files a batch goes on taking parts for.
const BATCH: usize = 256;

/// The weakest files kept of each part, so a large catalog that lost many
/// holders stays small in memory.
const LISTED_PER_PART: usize = 16;

fn part_of(content: &ContentId) -> usize {
  usize::from(content.0[0]) << 4 | usize::from(content.0[1]) >> 4
}

/// One file as a batch checked it.
pub(super) struct Checked {
  pub(super) content: ContentId,
  pub(super) size: u64,
  /// `None` when no holder had its layout record.
  pub(super) found: Option<CheckedShards>,
}

/// What holders keep of a file.
pub(super) struct CheckedShards {
  pub(super) status: FileStatus,
  pub(super) shards_per_group: u32,
}

#[derive(Debug)]
struct Part {
  at: Instant,
  spread: Spread,
  below_target: u64,
  shards_per_group: u32,
  weakest: Option<FileStatus>,
  /// Files below target, the weakest first.
  listed: Vec<FileStatus>,
}

/// The parts checked so far.
#[derive(Debug, Default)]
pub(super) struct Survey {
  parts: BTreeMap<usize, Part>,
}

impl Survey {
  /// Whether every part was checked.
  pub(super) fn is_complete(&self) -> bool {
    self.parts.len() == PARTS
  }

  /// Forgets the parts checked before `oldest`.
  pub(super) fn forget_before(&mut self, oldest: Instant) {
    self.parts.retain(|_, part| part.at >= oldest);
  }

  /// The parts to check next, with their files in `contents`, which are in
  /// order: those never checked, then those checked longest ago, before
  /// `until`. Empty when there are none.
  pub(super) fn next(
    &self,
    contents: &[ContentId],
    until: Option<Instant>,
  ) -> Vec<(usize, Range<usize>)> {
    let mut due: Vec<(Option<Instant>, usize)> = (0..PARTS)
      .map(|part| (self.parts.get(&part).map(|checked| checked.at), part))
      .filter(|(at, _)| at.is_none_or(|at| until.is_some_and(|until| at < until)))
      .collect();
    due.sort_unstable();
    let mut batch = Vec::new();
    let mut files = 0;
    for (_, part) in due {
      let start = contents.partition_point(|content| part_of(content) < part);
      let len = contents[start..].partition_point(|content| part_of(content) == part);
      batch.push((part, start..start + len));
      files += len;
      if files >= BATCH {
        break;
      }
    }
    batch
  }

  /// Takes what a batch found in `parts`, replacing what was known of them.
  pub(super) fn take(&mut self, parts: impl Iterator<Item = usize>, files: Vec<Checked>) {
    let at = Instant::now();
    let mut batch: BTreeMap<usize, Part> = parts
      .map(|part| {
        let empty = Part {
          at,
          spread: Spread::default(),
          below_target: 0,
          shards_per_group: 0,
          weakest: None,
          listed: Vec::new(),
        };
        (part, empty)
      })
      .collect();
    for file in files {
      let Some(part) = batch.get_mut(&part_of(&file.content)) else {
        continue;
      };
      let Some(CheckedShards {
        status,
        shards_per_group,
      }) = file.found
      else {
        part.spread.unknown.add(file.size);
        continue;
      };
      part.spread.of(&status).add(file.size);
      part.shards_per_group = part.shards_per_group.max(shards_per_group);
      let weakest = part.weakest.as_ref();
      if weakest.is_none_or(|weakest| status.spare() < weakest.spare()) {
        part.weakest = Some(status.clone());
      }
      if status.below_target > 0 {
        part.below_target += 1;
        part.listed.push(status);
      }
    }
    for part in batch.values_mut() {
      part.listed.sort_by_key(FileStatus::spare);
      part.listed.truncate(LISTED_PER_PART);
    }
    self.parts.append(&mut batch);
  }

  /// What the survey knows of a catalog that lists `files` files.
  pub(super) fn status(&self, files: u64) -> CatalogStatus {
    let mut status = CatalogStatus {
      files,
      ..CatalogStatus::default()
    };
    let mut listed: Vec<&FileStatus> = Vec::new();
    let mut weakest: Option<&FileStatus> = None;
    for part in self.parts.values() {
      status.spread.merge(&part.spread);
      status.below_target += part.below_target;
      status.shards_per_group = status.shards_per_group.max(part.shards_per_group);
      listed.extend(&part.listed);
      weakest = weakest
        .into_iter()
        .chain(&part.weakest)
        .min_by_key(|file| file.spare());
    }
    listed.sort_by_key(|file| file.spare());
    listed.truncate(MAX_LISTED);
    status.weakest = weakest.cloned();
    status.listed = listed.into_iter().cloned().collect();
    status
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn content(n: u32) -> ContentId {
    ContentId(*blake3::hash(&n.to_le_bytes()).as_bytes())
  }

  fn checked(content: ContentId, fewest_live: u32) -> Checked {
    Checked {
      content,
      size: 10,
      found: Some(CheckedShards {
        status: FileStatus {
          content,
          path: String::new(),
          below_target: u32::from(fewest_live < 36),
          fewest_live,
          target: 36,
          data: 10,
        },
        shards_per_group: 40,
      }),
    }
  }

  #[test]
  fn a_large_catalog_is_covered_once_before_a_part_is_checked_again() {
    let mut contents: Vec<ContentId> = (0..20_000).map(content).collect();
    contents.sort_unstable_by_key(|content| content.0);
    let mut survey = Survey::default();
    let mut seen = 0;
    while !survey.is_complete() {
      let batch = survey.next(&contents, None);
      let files: Vec<Checked> = batch
        .iter()
        .flat_map(|(_, range)| &contents[range.clone()])
        .map(|content| checked(*content, 40))
        .collect();
      assert!(files.len() < 2 * BATCH, "{} files", files.len());
      seen += files.len();
      survey.take(batch.into_iter().map(|(part, _)| part), files);
      assert_eq!(survey.status(20_000).checked(), seen as u64);
    }
    assert_eq!(seen, contents.len());
    assert!(survey.next(&contents, None).is_empty());

    // Checked again, a file that lost shards replaces what was known of it.
    let batch = survey.next(&contents, Some(Instant::now()));
    let files: Vec<Checked> = batch
      .iter()
      .flat_map(|(_, range)| &contents[range.clone()])
      .enumerate()
      .map(|(n, content)| checked(*content, if n == 7 { 9 } else { 30 - n as u32 % 10 }))
      .collect();
    let again = files.len() as u64;
    survey.take(batch.into_iter().map(|(part, _)| part), files);
    let status = survey.status(20_000);
    assert_eq!(status.checked(), 20_000);
    assert_eq!(status.below_target, again);
    assert_eq!(status.needs_source(), 1);
    assert_eq!(status.weakest.map(|file| file.fewest_live), Some(9));
    let live: Vec<u32> = status.listed.iter().map(|file| file.fewest_live).collect();
    assert!(live.is_sorted(), "the weakest file is not listed first");
  }
}
