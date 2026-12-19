//! Mounts that `fuser` serves without another program: FUSE on Linux, NFS
//! on macOS 27.

use ::fuser;

macro_rules! methods_by_version {
  () => {
    fn destroy(&self) {
      self.ended();
    }

    fn open(&self, _: &Request, node: INodeNo, _: OpenFlags, _: bool, reply: ReplyOpen) {
      self.open_file(node, reply);
    }
  };
}

#[path = "fs.rs"]
mod fs;

pub(in crate::mount) use fs::mount;
