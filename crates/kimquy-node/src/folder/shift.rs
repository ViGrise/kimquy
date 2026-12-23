//! Moves files and folders on the drives of this machine without ever taking
//! the place of something else.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Whether something is at `path`, a link that leads nowhere included.
pub(super) fn is_taken(path: &Path) -> bool {
  fs::symlink_metadata(path).is_ok()
}

/// Whether `from` and `to` are two spellings of one name, on a system that
/// takes both for the same file.
pub(super) fn is_respelled(from: &Path, to: &Path) -> bool {
  from != to
    && from.parent() == to.parent()
    && matches!((fs::canonicalize(from), fs::canonicalize(to)), (Ok(a), Ok(b)) if a == b)
}

/// Moves `from` to `to`, and fails with [`io::ErrorKind::AlreadyExists`] when
/// something is there. Between drives it is copied first, and `check` ends
/// that with an error; whatever fails, one of the two places has all of it.
pub(super) fn shift(from: &Path, to: &Path, check: &dyn Fn() -> io::Result<()>) -> io::Result<()> {
  if is_respelled(from, to) {
    return fs::rename(from, to);
  }
  if is_taken(to) {
    return Err(io::ErrorKind::AlreadyExists.into());
  }
  if fs::symlink_metadata(from)?.is_file() {
    // A link, unlike a rename, never takes the place of a file.
    match fs::hard_link(from, to) {
      Ok(()) => {
        return fs::remove_file(from).inspect_err(|_| {
          let _ = fs::remove_file(to);
        });
      }
      Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Err(e),
      // The drive has no links, or it is another drive.
      Err(_) => {}
    }
  }
  match fs::rename(from, to) {
    Err(e) if e.kind() == io::ErrorKind::CrossesDevices => copy_over(from, to, check),
    done => done,
  }
}

/// Moves `from` to `to` on another drive. The copy has a hidden name, which
/// scans leave out, until it is whole.
fn copy_over(from: &Path, to: &Path, check: &dyn Fn() -> io::Result<()>) -> io::Result<()> {
  let mut hidden = OsString::from(".");
  hidden.push(to.file_name().unwrap_or_default());
  hidden.push(".kimquy-new");
  let copy = to.with_file_name(hidden);
  // One that a node left when it was stopped.
  remove_if_there(&copy)?;
  let copied = copy_tree(from, &copy, check).and_then(|()| {
    if is_taken(to) {
      return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(&copy, to)
  });
  if copied.is_err() {
    let _ = remove_if_there(&copy);
  }
  copied?;
  remove(from).map_err(|e| {
    let message = format!("it was copied, and the original cannot be deleted: {e}");
    io::Error::new(e.kind(), message)
  })
}

fn copy_tree(from: &Path, to: &Path, check: &dyn Fn() -> io::Result<()>) -> io::Result<()> {
  let mut waiting: Vec<(PathBuf, PathBuf)> = vec![(from.into(), to.into())];
  while let Some((from, to)) = waiting.pop() {
    check()?;
    let found = fs::symlink_metadata(&from)?;
    if found.is_dir() {
      fs::create_dir(&to)?;
      for entry in fs::read_dir(&from)? {
        let name = entry?.file_name();
        waiting.push((from.join(&name), to.join(&name)));
      }
    } else if found.is_symlink() {
      copy_link(&from, &to)?;
    } else if found.is_file() {
      fs::copy(&from, &to)?;
      // The node knows a file it read by its time.
      let copy = fs::OpenOptions::new().write(true).open(&to);
      let _ = copy.and_then(|copy| copy.set_modified(found.modified()?));
    } else {
      return Err(io::Error::new(
        io::ErrorKind::Unsupported,
        format!("{} is no file that can be copied", from.display()),
      ));
    }
  }
  Ok(())
}

#[cfg(unix)]
fn copy_link(from: &Path, to: &Path) -> io::Result<()> {
  std::os::unix::fs::symlink(fs::read_link(from)?, to)
}

#[cfg(not(unix))]
fn copy_link(from: &Path, _to: &Path) -> io::Result<()> {
  Err(io::Error::new(
    io::ErrorKind::Unsupported,
    format!("{} is a link, which cannot be copied", from.display()),
  ))
}

/// Deletes a file, a link itself, or a folder with all that is in it.
pub(super) fn remove(path: &Path) -> io::Result<()> {
  if fs::symlink_metadata(path)?.is_dir() {
    fs::remove_dir_all(path)
  } else {
    fs::remove_file(path)
  }
}

fn remove_if_there(path: &Path) -> io::Result<()> {
  match remove(path) {
    Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
    done => done,
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  type TestResult = io::Result<()>;

  fn tree(root: &Path) -> io::Result<PathBuf> {
    let from = root.join("songs");
    fs::create_dir_all(from.join("old/empty"))?;
    fs::write(from.join("a.txt"), "a")?;
    fs::write(from.join("old/.b"), "b")?;
    Ok(from)
  }

  #[test]
  fn a_copy_to_another_drive_brings_everything_along() -> TestResult {
    let work = tempfile::tempdir()?;
    let from = tree(work.path())?;
    let outside = work.path().join("outside.txt");
    fs::write(&outside, "stays")?;
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, from.join("link"))?;
    let changed = fs::metadata(from.join("a.txt"))?.modified()?;
    let to = work.path().join("music");
    // What a node left when it was stopped.
    fs::create_dir(work.path().join(".music.kimquy-new"))?;
    copy_over(&from, &to, &|| Ok(()))?;
    assert!(!from.exists() && to.join("old/empty").is_dir());
    assert_eq!(fs::read(to.join("old/.b"))?, b"b");
    assert_eq!(fs::metadata(to.join("a.txt"))?.modified()?, changed);
    #[cfg(unix)]
    assert_eq!(fs::read_link(to.join("link"))?, outside);
    assert_eq!(fs::read(&outside)?, b"stays");
    assert_eq!(fs::read_dir(work.path())?.count(), 2);
    Ok(())
  }

  #[test]
  fn a_copy_that_fails_leaves_the_original_whole_and_nothing_else() -> TestResult {
    let work = tempfile::tempdir()?;
    let from = tree(work.path())?;
    let steps = std::cell::Cell::new(0);
    let check = || {
      steps.set(steps.get() + 1);
      if steps.get() > 3 {
        return Err(io::Error::other("the node is stopping"));
      }
      Ok(())
    };
    assert!(copy_over(&from, &work.path().join("music"), &check).is_err());
    assert_eq!(fs::read(from.join("a.txt"))?, b"a");
    assert_eq!(fs::read(from.join("old/.b"))?, b"b");
    assert_eq!(fs::read_dir(work.path())?.count(), 1);
    Ok(())
  }

  #[test]
  fn nothing_is_replaced_but_a_name_may_change_its_letters() -> TestResult {
    let work = tempfile::tempdir()?;
    let at = |name: &str| work.path().join(name);
    fs::write(at("a.txt"), "a")?;
    fs::write(at("b.txt"), "b")?;
    fs::create_dir(at("folder"))?;
    fs::create_dir(at("empty"))?;
    let check: &dyn Fn() -> io::Result<()> = &|| Ok(());
    for (from, to) in [("a.txt", "b.txt"), ("a.txt", "empty"), ("folder", "empty")] {
      let refused = shift(&at(from), &at(to), check).map_err(|e| e.kind());
      assert_eq!(refused, Err(io::ErrorKind::AlreadyExists), "{from} {to}");
    }
    assert_eq!(fs::read(at("b.txt"))?, b"b");
    shift(&at("a.txt"), &at("A.txt"), check)?;
    shift(&at("folder"), &at("Folder"), check)?;
    let mut names = Vec::new();
    for entry in fs::read_dir(work.path())? {
      names.push(entry?.file_name());
    }
    names.sort();
    assert_eq!(names, ["A.txt", "Folder", "b.txt", "empty"]);
    Ok(())
  }
}
