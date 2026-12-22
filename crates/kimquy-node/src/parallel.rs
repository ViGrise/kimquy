//! Work spread over the threads `compute.threads` allows.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::lock;

/// Applies `work` to every item on up to `threads` threads and returns the
/// results in the order of the items. Threads take the next item as they
/// finish one, so items of uneven size share them well. Blocks until all are
/// done.
pub(crate) fn map<T: Sync, R: Send>(
  threads: usize,
  items: &[T],
  work: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
  let threads = threads.clamp(1, items.len().max(1));
  if threads == 1 {
    return items.iter().map(work).collect();
  }
  let next = AtomicUsize::new(0);
  let done = Mutex::new(Vec::with_capacity(items.len()));
  std::thread::scope(|scope| {
    for _ in 0..threads {
      scope.spawn(|| {
        while let Some((index, item)) = {
          let index = next.fetch_add(1, Ordering::Relaxed);
          items.get(index).map(|item| (index, item))
        } {
          let result = work(item);
          lock(&done).push((index, result));
        }
      });
    }
  });
  let mut done = done.into_inner().unwrap_or_else(|p| p.into_inner());
  done.sort_unstable_by_key(|(index, _)| *index);
  done.into_iter().map(|(_, result)| result).collect()
}

/// What `compute.threads = 0` stands for: half of the machine's threads.
pub(crate) fn default_threads() -> usize {
  std::thread::available_parallelism().map_or(1, |n| n.get().div_ceil(2))
}
