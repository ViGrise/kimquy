//! Which shard of each group placement assigns to this node, kept between
//! rounds. Placement depends on the file and the holders alone, so it is
//! computed when a file or the holders change, and a round over a catalog
//! where nothing changed only compares it with what the store holds.

use std::collections::HashMap;
use std::sync::Arc;

use kimquy_content::ContentId;
use kimquy_erasure::{LayoutId, LayoutShape, ShardId};
use kimquy_replicate::placement::{Holder, Limits, Placement};

use crate::{NodeError, parallel};

/// Groups placed in one piece of work, so threads share large files.
const PIECE: usize = 64;

/// Stands for no shard: a group has fewer shards than this.
const NONE: u16 = u16::MAX;

/// The shards of a catalog's files that placement assigns to this node.
#[derive(Default)]
pub(in crate::node) struct Assigned {
  /// The holders the assignments follow from, by NodeID, with the limits.
  by: Option<(Vec<Holder>, Limits)>,
  files: HashMap<ContentId, Assignment>,
}

/// The shards of one file that placement assigns to this node.
struct Assignment {
  layout: LayoutId,
  shape: LayoutShape,
  /// The shard index of each group, or [`NONE`].
  mine: Box<[u16]>,
}

/// A file to place: its layout record's ID and its sizes.
pub(super) type Unplaced = (ContentId, LayoutId, LayoutShape);

impl Assigned {
  /// Forgets what other holders and limits than `by` led to, and the files
  /// `listed` does not accept.
  pub(super) fn follow(&mut self, by: (Vec<Holder>, Limits), listed: impl Fn(&ContentId) -> bool) {
    if self.by.as_ref() != Some(&by) {
      self.files.clear();
      self.by = Some(by);
    }
    self.files.retain(|content, _| listed(content));
  }

  /// Whether the shards of the file with this layout are known.
  pub(super) fn knows(&self, content: &ContentId, layout: &LayoutId) -> bool {
    self.files.get(content).is_some_and(|a| a.layout == *layout)
  }

  /// Places every group of `files` on up to `threads` threads.
  pub(super) async fn place(
    &mut self,
    files: Vec<Unplaced>,
    placement: &Arc<Placement>,
    threads: usize,
  ) -> Result<(), NodeError> {
    if files.is_empty() {
      return Ok(());
    }
    let placement = Arc::clone(placement);
    let placed = tokio::task::spawn_blocking(move || {
      let pieces: Vec<(usize, usize)> = files
        .iter()
        .enumerate()
        .flat_map(|(file, (_, _, shape))| {
          (0..shape.group_count())
            .step_by(PIECE)
            .map(move |g| (file, g))
        })
        .collect();
      let indices = parallel::map(threads, &pieces, |&(file, first)| {
        let (content, _, shape) = &files[file];
        let groups = first..shape.group_count().min(first + PIECE);
        let shards = shape.params.total() as u16;
        groups
          .map(|group| {
            let placed = placement.place(&content.0, group as u32, shards);
            let mine = placed.iter().position(|holder| *holder == Some(0));
            mine.map_or(NONE, |index| index as u16)
          })
          .collect::<Vec<u16>>()
      });
      let mut mine: Vec<Vec<u16>> = vec![Vec::new(); files.len()];
      for ((file, _), indices) in pieces.into_iter().zip(indices) {
        mine[file].extend(indices);
      }
      files.into_iter().zip(mine).collect::<Vec<_>>()
    })
    .await
    .map_err(|e| NodeError::Unavailable(e.to_string()))?;
    for ((content, layout, shape), mine) in placed {
      let assignment = Assignment {
        layout,
        shape,
        mine: mine.into(),
      };
      self.files.insert(content, assignment);
    }
    Ok(())
  }

  /// Whether shard `id` is assigned to this node.
  pub(super) fn assigns(&self, id: &ShardId) -> bool {
    let file = self.files.get(&id.content_id);
    file.is_some_and(|file| file.mine.get(id.group as usize) == Some(&id.index))
  }

  /// The groups of `content` that need work when the store holds the shards
  /// `held`, sorted: those where it lacks the shard assigned to this node
  /// or holds another.
  pub(super) fn unsettled<'a>(
    &'a self,
    content: &ContentId,
    held: &'a [ShardId],
  ) -> impl Iterator<Item = Unsettled<'a>> {
    let assignment = self.files.get(content);
    let mut rest = held;
    assignment.into_iter().flat_map(move |assignment| {
      let shape = assignment.shape;
      assignment
        .mine
        .iter()
        .enumerate()
        .filter_map(move |(group, &mine)| {
          let of_group = rest.partition_point(|id| id.group as usize <= group);
          let (held, after) = rest.split_at(of_group);
          rest = after;
          let settled = match held {
            [] => mine == NONE,
            [id] => id.index == mine,
            _ => false,
          };
          (!settled).then(|| Unsettled {
            group,
            held,
            shard_len: shape.shard_len(group).unwrap_or(0),
          })
        })
    })
  }
}

/// A group whose shards in the store differ from those assigned.
pub(super) struct Unsettled<'a> {
  pub(super) group: usize,
  /// The shards of the group the store holds.
  pub(super) held: &'a [ShardId],
  pub(super) shard_len: u64,
}

#[cfg(test)]
mod tests {
  use super::*;
  use kimquy_content::BlockSize;
  use kimquy_erasure::CodingParams;

  type TestResult = Result<(), Box<dyn std::error::Error>>;

  fn holders(count: u8) -> Vec<Holder> {
    (0..count)
      .map(|n| Holder {
        node: *blake3::hash(&[n]).as_bytes(),
        capacity: 1 << 30,
        country: None,
        network: None,
      })
      .collect()
  }

  #[tokio::test]
  async fn only_groups_whose_shards_differ_from_placement_need_work() -> TestResult {
    let (holders, limits) = (holders(12), Limits::default());
    let placement = Arc::new(Placement::new(&holders, limits));
    let params = CodingParams::new(4, 4)?;
    let len = 150 * BlockSize::MIN.group_size(4);
    let shape = LayoutShape {
      original_len: len,
      stored_len: len,
      params,
      block_size: BlockSize::MIN,
    };
    let (content, layout) = (ContentId([7; 32]), LayoutId([8; 32]));
    let mut assigned = Assigned::default();
    assigned.follow((holders.clone(), limits), |_| true);
    let file = (content, layout, shape);
    assigned.place(vec![file], &placement, 3).await?;

    let shard = |group: usize, index: usize| ShardId {
      content_id: content,
      group: group as u32,
      index: index as u16,
    };
    let mine: Vec<(usize, usize)> = (0..150)
      .filter_map(|group| {
        let placed = placement.place(&content.0, group as u32, 8);
        let index = placed.iter().position(|holder| *holder == Some(0))?;
        Some((group, index))
      })
      .collect();
    let groups = |held: &[ShardId]| -> Vec<usize> {
      assigned
        .unsettled(&content, held)
        .map(|unsettled| unsettled.group)
        .collect()
    };
    let all: Vec<usize> = mine.iter().map(|(group, _)| *group).collect();
    assert!(all.len() > 75 && all.len() < 150, "{} groups", all.len());
    assert_eq!(groups(&[]), all);
    let mut held: Vec<ShardId> = mine.iter().map(|&(g, i)| shard(g, i)).collect();
    assert!(groups(&held).is_empty());

    // One shard is lost, one is of another holder, and one is too many.
    held.remove(5);
    let (moved, index) = mine[20];
    held[19] = shard(moved, (index + 1) % 8);
    let spare = (0..150).find(|g| !all.contains(g)).ok_or("none spare")?;
    held.push(shard(spare, 0));
    held.sort_unstable_by_key(|id| (id.group, id.index));
    let mut expected = vec![mine[5].0, moved, spare];
    expected.sort_unstable();
    assert_eq!(groups(&held), expected);
    Ok(())
  }

  #[tokio::test]
  async fn a_change_of_holders_places_files_again() -> TestResult {
    let limits = Limits::default();
    let shape = LayoutShape {
      original_len: 10,
      stored_len: 10,
      params: CodingParams::new(4, 4)?,
      block_size: BlockSize::MIN,
    };
    let (content, layout) = (ContentId([7; 32]), LayoutId([8; 32]));
    let mut entries = holders(9);
    let placement = Arc::new(Placement::new(&entries, limits));
    let mut assigned = Assigned::default();
    assigned.follow((entries.clone(), limits), |_| true);
    let file = (content, layout, shape);
    assigned.place(vec![file], &placement, 1).await?;
    assigned.follow((entries.clone(), limits), |_| true);
    assert!(assigned.knows(&content, &layout));
    assert!(!assigned.knows(&content, &LayoutId([9; 32])));

    entries[3].capacity *= 2;
    assigned.follow((entries, limits), |_| true);
    assert!(!assigned.knows(&content, &layout));
    Ok(())
  }
}
