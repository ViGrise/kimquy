//! How a mount reaches the operating system: FUSE on Linux, the NFS client
//! of macOS 27, and macFUSE on an earlier macOS in a build with the
//! `macfuse` feature.

use std::path::Path;
use std::sync::Arc;

use super::Files;
use crate::NodeError;

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod built_in;
#[cfg(all(target_os = "macos", feature = "macfuse"))]
mod macfuse;

/// A running mount. Dropping it unmounts the folder.
pub(super) enum Session {
  #[cfg(any(target_os = "linux", target_os = "macos"))]
  BuiltIn(#[allow(dead_code)] ::fuser::BackgroundSession),
  #[cfg(all(target_os = "macos", feature = "macfuse"))]
  MacFuse(#[allow(dead_code)] ::fuser_macfuse::BackgroundSession),
}

#[cfg(target_os = "linux")]
pub(super) fn mount(files: &Arc<Files>, folder: &Path) -> Result<Session, NodeError> {
  built_in::mount(Arc::clone(files), folder, &[]).map(Session::BuiltIn)
}

/// First version of macOS whose NFS client mounts without macFUSE.
#[cfg(target_os = "macos")]
const BUILT_IN_SINCE: u32 = 27;

#[cfg(target_os = "macos")]
pub(super) fn mount(files: &Arc<Files>, folder: &Path) -> Result<Session, NodeError> {
  if macos_version()? >= BUILT_IN_SINCE {
    // The folder of a node that was killed is unmounted as its process ends;
    // otherwise whatever uses it would wait for minutes.
    let options = [::fuser::MountOption::AutoUnmount];
    return built_in::mount(Arc::clone(files), folder, &options).map(Session::BuiltIn);
  }
  #[cfg(feature = "macfuse")]
  return macfuse::mount(Arc::clone(files), folder, &[]).map(Session::MacFuse);
  #[cfg(not(feature = "macfuse"))]
  Err(NodeError::Unavailable(format!(
    "mounting needs macOS {BUILT_IN_SINCE}, or macFUSE and a build of kimquy with the macfuse feature"
  )))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(super) fn mount(_: &Arc<Files>, _: &Path) -> Result<Session, NodeError> {
  Err(NodeError::Unavailable(
    "mounting is built for Linux and macOS; kimquy get reads single files".into(),
  ))
}

/// The first number of the macOS version.
#[cfg(target_os = "macos")]
fn macos_version() -> Result<u32, NodeError> {
  let output = std::process::Command::new("/usr/bin/sw_vers")
    .arg("-productVersion")
    .output()?;
  String::from_utf8_lossy(&output.stdout)
    .split('.')
    .next()
    .and_then(|major| major.trim().parse().ok())
    .ok_or_else(|| NodeError::Unavailable("sw_vers gave no macOS version".into()))
}
