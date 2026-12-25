//! What a user interface asks of a node.
//!
//! Every operation is a [`Call`], answered as JSON by [`Api::call`]. The
//! desktop app makes calls in process, and [`http`] serves the same ones to a
//! browser, so one interface works in both. Calls reach the node through its
//! control channel, as the command line does, and settings are changed in the
//! configuration file.

mod api;
mod browse;
mod call;
mod error;
#[cfg(feature = "http")]
mod events;
#[cfg(feature = "http")]
mod feeds;
mod files;
#[cfg(feature = "http")]
pub mod guest;
#[cfg(feature = "http")]
pub mod http;
#[cfg(feature = "http")]
mod shell;
#[cfg(feature = "http")]
mod terminal;
mod uploads;
mod view;

pub use api::{Api, Host, NodeState, Places, Restart};
pub use call::{
  Arrivals, ArrivedFile, Call, Destination, FileOnItsWay, FolderBelow, GivenFile, LicenseClaim,
  NewCatalog, NewFile, SearchFor,
};
pub use error::ApiError;
pub use uploads::NotTaken;
