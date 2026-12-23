//! Files that a person sends from another computer. Each arrives in pieces,
//! so proxies that limit the size of a request let it through, and it goes on
//! where it stopped when the connection broke or the node was restarted. What
//! arrived waits in the store folder until the node publishes it.

#[cfg(feature = "http")]
use std::collections::HashSet;
use std::fs;
use std::io;
#[cfg(feature = "http")]
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use kimquy_content::ContentId;
use serde_json::{Value as Json, json};

use crate::ApiError;
use crate::error::refused;

/// The folder in the store that holds files on their way.
const FOLDER: &str = "uploads";
/// How long a file that nobody goes on sending stays.
const KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// Space on the drive that files on their way leave free.
const RESERVE: u64 = 256 << 20;
/// How many ended jobs are remembered, for an answer that was lost.
const JOBS: usize = 100;

/// Why a piece was not taken.
#[cfg(feature = "http")]
pub(crate) enum NotTaken {
  /// The file goes on at another place.
  Elsewhere(u64),
  /// An earlier piece is still being written; the sender tries again.
  Busy,
  Refused(ApiError),
}

#[cfg(feature = "http")]
impl From<ApiError> for NotTaken {
  fn from(e: ApiError) -> Self {
    Self::Refused(e)
  }
}

#[cfg(feature = "http")]
impl From<io::Error> for NotTaken {
  fn from(e: io::Error) -> Self {
    Self::Refused(e.into())
  }
}

/// Files on their way, and the jobs that publish those that arrived.
pub(crate) struct Uploads {
  folder: PathBuf,
  /// The files a piece is written to right now.
  #[cfg(feature = "http")]
  writing: Mutex<HashSet<String>>,
  /// The jobs, oldest first; `None` while one works.
  jobs: Mutex<Vec<(String, Option<Json>)>>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
  mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Uploads {
  pub fn new(store: &Path) -> Self {
    Self {
      folder: store.join(FOLDER),
      #[cfg(feature = "http")]
      writing: Mutex::default(),
      jobs: Mutex::default(),
    }
  }

  /// Begins the file that the sender calls `key`, or goes on with it, and
  /// answers its id and how much of it is here.
  pub fn open(&self, key: &str, size: u64) -> Result<Json, ApiError> {
    fs::create_dir_all(&self.folder)?;
    self.remove_old()?;
    let id = ContentId::of_reader(format!("{size} {key}").as_bytes())?.to_string();
    let path = self.path(&id)?;
    let here = match fs::metadata(&path) {
      Ok(there) if there.len() <= size => there.len(),
      Ok(_) => {
        fs::remove_file(&path)?;
        0
      }
      Err(e) if e.kind() == io::ErrorKind::NotFound => 0,
      Err(e) => return Err(e.into()),
    };
    let free = fs4::available_space(&self.folder)?;
    if free < (size - here).saturating_add(RESERVE) {
      return Err(refused(format!(
        "the node's drive has {} MiB free, too little for this file",
        free >> 20
      )));
    }
    fs::OpenOptions::new()
      .create(true)
      .append(true)
      .open(&path)?;
    Ok(json!({ "id": id, "here": here }))
  }

  /// Adds `piece` to a file, of which `at` bytes must be here, and returns
  /// how many are here then.
  #[cfg(feature = "http")]
  pub fn add(&self, id: &str, at: u64, piece: &[u8]) -> Result<u64, NotTaken> {
    let path = self.path(id)?;
    let _writing = self.writing(id).ok_or(NotTaken::Busy)?;
    let mut file = fs::OpenOptions::new()
      .append(true)
      .open(&path)
      .map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => refused("this file is no longer on its way; send it again"),
        _ => e.into(),
      })?;
    let here = file.metadata()?.len();
    if here != at {
      return Err(NotTaken::Elsewhere(here));
    }
    if let Err(e) = file.write_all(piece) {
      // Half a piece would shift all that follows.
      file.set_len(at)?;
      return Err(e.into());
    }
    Ok(at + piece.len() as u64)
  }

  /// Forgets a file that is not sent to its end.
  pub fn discard(&self, id: &str) -> Result<(), ApiError> {
    match fs::remove_file(self.path(id)?) {
      Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
      _ => Ok(()),
    }
  }

  /// The file that arrived, when all its `size` bytes are here.
  pub fn arrived(&self, id: &str, size: u64) -> Result<PathBuf, ApiError> {
    let path = self.path(id)?;
    match fs::metadata(&path) {
      Ok(file) if file.len() == size => Ok(path),
      _ => Err(refused("the file did not arrive whole; send it again")),
    }
  }

  /// Notes a job that begins. Returns false for one that began before, whose
  /// answer can be asked for.
  pub fn begin(&self, job: &str) -> bool {
    let mut jobs = locked(&self.jobs);
    if jobs.iter().any(|(id, _)| id == job) {
      return false;
    }
    while jobs.len() >= JOBS
      && let Some(ended) = jobs.iter().position(|(_, answer)| answer.is_some())
    {
      jobs.remove(ended);
    }
    jobs.push((job.into(), None));
    true
  }

  /// Notes what became of the files of a job.
  pub fn end(&self, job: &str, answer: Json) {
    let mut jobs = locked(&self.jobs);
    if let Some(ended) = jobs.iter_mut().find(|(id, _)| id == job) {
      ended.1 = Some(answer);
    }
  }

  /// What became of the files of a job; `files` is null while it works.
  pub fn job(&self, job: &str) -> Result<Json, ApiError> {
    let jobs = locked(&self.jobs);
    let (_, answer) = jobs
      .iter()
      .find(|(id, _)| id == job)
      .ok_or_else(|| refused("the node was restarted meanwhile; try again"))?;
    Ok(json!({ "files": answer }))
  }

  fn path(&self, id: &str) -> Result<PathBuf, ApiError> {
    let id: ContentId = id.parse().map_err(refused)?;
    Ok(self.folder.join(format!("{id}.part")))
  }

  #[cfg(feature = "http")]
  fn writing(&self, id: &str) -> Option<Writing<'_>> {
    let id = id.to_ascii_lowercase();
    locked(&self.writing)
      .insert(id.clone())
      .then_some(Writing { uploads: self, id })
  }

  fn remove_old(&self) -> Result<(), ApiError> {
    for entry in fs::read_dir(&self.folder)? {
      let entry = entry?;
      let age = entry
        .metadata()
        .and_then(|file| file.modified())
        .ok()
        .and_then(|changed| changed.elapsed().ok());
      if age.is_some_and(|age| age > KEPT) {
        let _ = fs::remove_file(entry.path());
      }
    }
    Ok(())
  }
}

/// Marks a file that a piece is written to.
#[cfg(feature = "http")]
struct Writing<'a> {
  uploads: &'a Uploads,
  id: String,
}

#[cfg(feature = "http")]
impl Drop for Writing<'_> {
  fn drop(&mut self) {
    locked(&self.uploads.writing).remove(&self.id);
  }
}
