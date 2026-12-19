//! The file system requests of a mount. The parent module names the version
//! of `fuser` that serves them as `fuser`, and writes the methods whose
//! signatures differ between versions in `methods_by_version`.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use super::fuser;
use super::fuser::{
  BackgroundSession, Config, Errno, FileAttr, FileHandle, FileType, Filesystem, FopenFlags,
  Generation, INodeNo, LockOwner, MountOption, OpenFlags, ReplyAttr, ReplyData, ReplyDirectory,
  ReplyEmpty, ReplyEntry, ReplyOpen, Request,
};

use crate::mount::Files;
use crate::mount::reader::FileReader;
use crate::mount::tree::{Entry, Kind};
use crate::{NodeError, lock};

/// How long the system may keep names and attributes.
const TTL: Duration = Duration::from_secs(5);

/// Bytes the system is told a file's block holds, for its read size.
const BLOCK: u32 = 1 << 17;

pub(in crate::mount) fn mount(
  files: Arc<Files>,
  folder: &Path,
  options: &[MountOption],
) -> Result<BackgroundSession, NodeError> {
  let owner = std::fs::metadata(folder)?;
  let mut config = Config::default();
  config.mount_options = vec![MountOption::RO, MountOption::FSName("kimquy".into())];
  config.mount_options.extend_from_slice(options);
  let system = MountedCatalogs {
    files,
    uid: owner.uid(),
    gid: owner.gid(),
    open: Arc::default(),
    next: AtomicU64::new(1),
  };
  fuser::spawn_mount(system, folder, &config)
    .map_err(|e| NodeError::Unavailable(format!("cannot mount {}: {e}", folder.display())))
}

type OpenFiles = Arc<Mutex<HashMap<u64, Arc<Mutex<FileReader>>>>>;

struct MountedCatalogs {
  files: Arc<Files>,
  uid: u32,
  gid: u32,
  open: OpenFiles,
  next: AtomicU64,
}

impl MountedCatalogs {
  fn attributes(&self, node: u64, entry: &Entry) -> FileAttr {
    let time = UNIX_EPOCH + Duration::from_secs(entry.time);
    let (kind, perm, size) = match &entry.kind {
      Kind::Folder(_) => (FileType::Directory, 0o555, 0),
      Kind::File(file) => (FileType::RegularFile, 0o444, file.record.size),
    };
    FileAttr {
      ino: INodeNo(node),
      size,
      blocks: size.div_ceil(512),
      atime: time,
      mtime: time,
      ctime: time,
      crtime: time,
      kind,
      perm,
      nlink: 1,
      uid: self.uid,
      gid: self.gid,
      rdev: 0,
      blksize: BLOCK,
      flags: 0,
    }
  }
}

impl MountedCatalogs {
  fn ended(&self) {
    self.files.ended.store(true, Ordering::Relaxed);
  }

  fn open_file(&self, node: INodeNo, reply: ReplyOpen) {
    let file = match self
      .files
      .tree()
      .get(node.0)
      .map(|entry| entry.kind.clone())
    {
      Some(Kind::File(file)) => file,
      Some(Kind::Folder(_)) => return reply.error(Errno::EISDIR),
      None => return reply.error(Errno::ENOENT),
    };
    let handle = self.next.fetch_add(1, Ordering::Relaxed);
    let (files, open) = (Arc::clone(&self.files), Arc::clone(&self.open));
    // Opening may ask the network, so other requests go on meanwhile.
    self
      .files
      .runtime
      .spawn_blocking(move || match files.open(&file) {
        Ok(reader) => {
          lock(&open).insert(handle, Arc::new(Mutex::new(reader)));
          reply.opened(FileHandle(handle), FopenFlags::FOPEN_KEEP_CACHE);
        }
        Err(_) => reply.error(Errno::EIO),
      });
  }
}

impl Filesystem for MountedCatalogs {
  methods_by_version!();

  fn lookup(&self, _: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEntry) {
    let tree = self.files.tree();
    let found = name
      .to_str()
      .and_then(|name| tree.child(parent.0, name))
      .and_then(|node| tree.get(node).map(|entry| (node, entry)));
    match found {
      Some((node, entry)) => reply.entry(&TTL, &self.attributes(node, entry), Generation(0)),
      None => reply.error(Errno::ENOENT),
    }
  }

  fn getattr(&self, _: &Request, node: INodeNo, _: Option<FileHandle>, reply: ReplyAttr) {
    match self.files.tree().get(node.0) {
      Some(entry) => reply.attr(&TTL, &self.attributes(node.0, entry)),
      None => reply.error(Errno::ENOENT),
    }
  }

  fn readdir(
    &self,
    _: &Request,
    node: INodeNo,
    _: FileHandle,
    offset: u64,
    mut reply: ReplyDirectory,
  ) {
    let tree = self.files.tree();
    let Some(entry) = tree.get(node.0) else {
      return reply.error(Errno::ENOENT);
    };
    let Kind::Folder(children) = &entry.kind else {
      return reply.error(Errno::ENOTDIR);
    };
    let listed = [(".", node.0), ("..", entry.parent)]
      .into_iter()
      .chain(children.iter().map(|(name, child)| (name.as_str(), *child)));
    for (at, (name, child)) in (1u64..).zip(listed).skip(offset as usize) {
      let kind = match tree.get(child).map(|entry| &entry.kind) {
        Some(Kind::File(_)) => FileType::RegularFile,
        _ => FileType::Directory,
      };
      if reply.add(INodeNo(child), at, kind, name) {
        break;
      }
    }
    reply.ok();
  }

  fn read(
    &self,
    _: &Request,
    _: INodeNo,
    handle: FileHandle,
    offset: u64,
    size: u32,
    _: OpenFlags,
    _: Option<LockOwner>,
    reply: ReplyData,
  ) {
    let Some(reader) = lock(&self.open).get(&handle.0).cloned() else {
      return reply.error(Errno::EBADF);
    };
    self.files.runtime.spawn_blocking(move || {
      let read = lock(&reader).read_at(offset, size as usize);
      match read {
        Ok(bytes) => reply.data(&bytes),
        Err(_) => reply.error(Errno::EIO),
      }
    });
  }

  fn release(
    &self,
    _: &Request,
    _: INodeNo,
    handle: FileHandle,
    _: OpenFlags,
    _: Option<LockOwner>,
    _: bool,
    reply: ReplyEmpty,
  ) {
    lock(&self.open).remove(&handle.0);
    reply.ok();
  }
}
