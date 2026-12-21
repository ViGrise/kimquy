//! The calls an interface makes, as it writes them in JSON:
//! `{"method": "follow", "params": {"catalog": "…", "space": 1073741824}}`.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

/// One operation. Catalogs and files are named by their identifiers in
/// hexadecimal, sizes are in bytes and times in seconds since the Unix epoch.
#[derive(Debug, Clone, Deserialize)]
#[serde(
  tag = "method",
  content = "params",
  rename_all = "camelCase",
  rename_all_fields = "camelCase"
)]
pub enum Call {
  /// What the node is doing.
  State,
  /// Stops the node and starts it again with the configuration file as it
  /// is then.
  Restart,
  /// The node's catalogs, space and recent activity.
  Overview,
  /// A catalog's holders and durability. Asks every holder.
  Status {
    /// The catalog.
    catalog: String,
  },
  /// A page of a catalog's files.
  Files {
    /// The catalog.
    catalog: String,
    /// The last file of the page before.
    after: Option<String>,
  },
  /// The catalogs that the followed directories list.
  Listed,
  /// Catalogs that have fewer holders than they need. Asks the network.
  Needs,
  /// Files or listed catalogs that match words.
  Search(SearchFor),
  /// Every option with its value in effect.
  Options {
    /// For this catalog; for the whole node when left out.
    catalog: Option<String>,
  },
  /// The text of the configuration file.
  ConfigText,
  /// Whether the node would accept `text` as its configuration file.
  CheckConfig {
    /// The whole file.
    text: String,
  },
  /// Replaces the configuration file with `text`, when the node accepts it.
  WriteConfig {
    /// The whole file.
    text: String,
  },
  /// Changes options; `null` goes back to the default.
  SetOptions {
    /// For this catalog; for the whole node when left out.
    catalog: Option<String>,
    /// Values by option name.
    options: BTreeMap<String, Value>,
  },
  /// Follows a catalog.
  Follow {
    /// The catalog.
    catalog: String,
    /// Bytes to give it; 0 reads without holding.
    space: u64,
  },
  /// Stops following a catalog.
  Unfollow {
    /// The catalog.
    catalog: String,
  },
  /// Creates a catalog this node signs.
  CreateCatalog(NewCatalog),
  /// Publishes one file.
  PublishFile(NewFile),
  /// The publish folders and what is in them.
  Folders,
  /// Publishes every file of a folder.
  AddFolder {
    /// The folder, on the node's machine.
    path: String,
    /// The catalog, which this node signs.
    catalog: String,
    /// License of files that name none.
    license: Option<String>,
  },
  /// Stops publishing from a folder. What it published stays.
  RemoveFolder {
    /// The folder.
    path: String,
  },
}

/// Words and filters of a search.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchFor {
  /// The words.
  pub text: String,
  /// Only this catalog.
  pub catalog: Option<String>,
  /// Only this license id.
  pub license: Option<String>,
  /// Only this MIME type.
  pub media_type: Option<String>,
  /// Listed catalogs instead of files.
  #[serde(default)]
  pub catalogs: bool,
}

/// A catalog to create.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewCatalog {
  /// Name shown to others.
  pub name: String,
  /// Address for copyright complaints.
  pub contact: String,
  /// New file for the recovery key, on the node's machine.
  pub recovery_out: String,
}

/// A file to publish.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewFile {
  /// The catalog, which this node signs.
  pub catalog: String,
  /// The file, on the node's machine.
  pub file: String,
  /// Its title; the file name when left out.
  pub title: Option<String>,
  /// Its license id.
  pub license: String,
  /// Why a public-domain work is in the public domain.
  pub basis: Option<String>,
  /// Country codes where a public-domain claim holds, or `*`.
  #[serde(default)]
  pub jurisdictions: Vec<String>,
  /// Credit the license asks for.
  pub attribution: Option<String>,
}
