//! Compressed frames of whole files, kept in memory for a while. A whole
//! file is stored as the original, so each shard of a compressed file costs
//! compressing the frames it covers again, which takes seconds. Holders ask
//! for the shards of a group at about the same time, and audits come back to
//! the same files, so the work on a frame is shared.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use kimquy_content::{ContentError, ContentId};

/// Bytes of compressed frames kept, or twice a group where that is more.
const KEPT: usize = 64 << 20;

/// Most frames compressed at once: each encoder takes tens of megabytes.
const MOST_WORKERS: usize = 4;

/// A frame of a file's compressed stored stream, by its number.
type Key = (ContentId, usize);

type Frame = Arc<Vec<u8>>;

#[derive(Default)]
struct State {
  /// Each frame with the turn it was last used in.
  ready: HashMap<Key, (Frame, u64)>,
  by_turn: BTreeMap<u64, Key>,
  bytes: usize,
  turn: u64,
  busy: HashSet<Key>,
}

impl State {
  fn touch(&mut self, key: Key) -> Option<Frame> {
    self.turn += 1;
    let (frame, turn) = self.ready.get_mut(&key)?;
    self.by_turn.remove(turn);
    *turn = self.turn;
    self.by_turn.insert(self.turn, key);
    Some(Arc::clone(frame))
  }

  fn keep(&mut self, key: Key, frame: Frame, most: usize) {
    self.turn += 1;
    self.bytes += frame.len();
    self.ready.insert(key, (frame, self.turn));
    self.by_turn.insert(self.turn, key);
    while self.bytes > most {
      let Some((_, oldest)) = self.by_turn.pop_first() else {
        break;
      };
      if let Some((frame, _)) = self.ready.remove(&oldest) {
        self.bytes -= frame.len();
      }
    }
  }
}

pub(super) struct CompressedFrames {
  state: Mutex<State>,
  /// Signaled when a frame is done, which also frees its worker's place.
  done: Condvar,
  workers: usize,
}

impl CompressedFrames {
  pub(super) fn new() -> Self {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    Self {
      state: Mutex::default(),
      done: Condvar::new(),
      workers: (cores / 2).clamp(1, MOST_WORKERS),
    }
  }

  fn state(&self) -> MutexGuard<'_, State> {
    self.state.lock().unwrap_or_else(|p| p.into_inner())
  }

  /// The frames `numbers` of `content`, from memory or made with `compress`,
  /// several at once. Memory has room for the frames of a group, whose
  /// stored stream has `group_size` bytes, so holders that ask for its
  /// shards one after another share the work.
  pub(super) fn get(
    &self,
    content: ContentId,
    numbers: Range<usize>,
    group_size: usize,
    compress: impl Fn(usize) -> Result<Vec<u8>, ContentError> + Sync,
  ) -> Result<Vec<Frame>, ContentError> {
    let most = KEPT.max(group_size.saturating_mul(2));
    let next = AtomicUsize::new(numbers.start);
    let work = || {
      let mut made = Vec::new();
      loop {
        let number = next.fetch_add(1, Ordering::Relaxed);
        if number >= numbers.end {
          return Ok(made);
        }
        match self.frame((content, number), most, &compress) {
          Ok(frame) => made.push((number, frame)),
          Err(e) => {
            next.store(numbers.end, Ordering::Relaxed);
            return Err(e);
          }
        }
      }
    };
    let mut frames = std::thread::scope(|scope| {
      let helpers: Vec<_> = (1..self.workers.min(numbers.len()))
        .map(|_| scope.spawn(work))
        .collect();
      let mut frames = work()?;
      for helper in helpers {
        let made = helper
          .join()
          .map_err(|_| ContentError::Zstd("compressing a frame failed".into()))??;
        frames.extend(made);
      }
      Ok::<_, ContentError>(frames)
    })?;
    frames.sort_unstable_by_key(|(number, _)| *number);
    Ok(frames.into_iter().map(|(_, frame)| frame).collect())
  }

  /// One frame. Whoever asks for a frame that is being made waits for it.
  fn frame(
    &self,
    key: Key,
    most: usize,
    compress: impl Fn(usize) -> Result<Vec<u8>, ContentError>,
  ) -> Result<Frame, ContentError> {
    let mut state = self.state();
    loop {
      if let Some(frame) = state.touch(key) {
        return Ok(frame);
      }
      if !state.busy.contains(&key) && state.busy.len() < self.workers {
        break;
      }
      state = self.done.wait(state).unwrap_or_else(|p| p.into_inner());
    }
    state.busy.insert(key);
    drop(state);
    let place = Place { frames: self, key };
    let frame = Arc::new(compress(key.1)?);
    self.state().keep(key, Arc::clone(&frame), most);
    drop(place);
    Ok(frame)
  }

  /// Drops the frames of `content`, whose file gave wrong bytes.
  pub(super) fn forget(&self, content: ContentId) {
    let state = &mut *self.state();
    state.by_turn.retain(|_, key| key.0 != content);
    state.ready.retain(|key, (frame, _)| {
      let stays = key.0 != content;
      if !stays {
        state.bytes -= frame.len();
      }
      stays
    });
  }
}

/// A worker's place, given back even when compressing fails.
struct Place<'a> {
  frames: &'a CompressedFrames,
  key: Key,
}

impl Drop for Place<'_> {
  fn drop(&mut self) {
    self.frames.state().busy.remove(&self.key);
    self.frames.done.notify_all();
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_frame_asked_for_by_many_at_once_is_compressed_once() -> Result<(), ContentError> {
    let frames = CompressedFrames::new();
    let content = ContentId([1; 32]);
    let compressed = AtomicUsize::new(0);
    let compress = |number: usize| {
      compressed.fetch_add(1, Ordering::SeqCst);
      std::thread::sleep(std::time::Duration::from_millis(5));
      Ok(vec![number as u8; 10])
    };
    std::thread::scope(|scope| {
      let asks: Vec<_> = (0..20)
        .map(|_| scope.spawn(|| frames.get(content, 3..9, 1, compress)))
        .collect();
      for ask in asks {
        let got = ask
          .join()
          .map_err(|_| ContentError::Zstd("panicked".into()))??;
        let firsts: Vec<u8> = got.iter().map(|frame| frame[0]).collect();
        assert_eq!(firsts, [3, 4, 5, 6, 7, 8]);
      }
      Ok::<_, ContentError>(())
    })?;
    assert_eq!(compressed.load(Ordering::SeqCst), 6);
    Ok(())
  }

  #[test]
  fn a_failure_is_not_kept_and_memory_stays_bounded() -> Result<(), ContentError> {
    let frames = CompressedFrames::new();
    let content = ContentId([1; 32]);
    let fail = |_| Err(ContentError::Zstd("no".into()));
    assert!(frames.get(content, 0..8, 1, fail).is_err());
    let quarter = |_| Ok(vec![0; KEPT / 4]);
    assert_eq!(frames.get(content, 0..8, 1, quarter)?.len(), 8);
    assert!(frames.state().bytes <= KEPT);
    frames.forget(content);
    let state = frames.state();
    assert_eq!(
      (state.bytes, state.ready.len(), state.by_turn.len()),
      (0, 0, 0)
    );
    Ok(())
  }
}
