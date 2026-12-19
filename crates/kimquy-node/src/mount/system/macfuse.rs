//! Mounts through macFUSE, whose library the program links.

use ::fuser_macfuse as fuser;

macro_rules! methods_by_version {
  () => {
    fn destroy(&mut self) {
      self.ended();
    }

    fn open(&self, _: &Request, node: INodeNo, _: OpenFlags, reply: ReplyOpen) {
      self.open_file(node, reply);
    }
  };
}

// Each version of `fuser` compiles the file against its own types.
#[allow(clippy::duplicate_mod)]
#[path = "fs.rs"]
mod fs;

pub(in crate::mount) use fs::mount;
