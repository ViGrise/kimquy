//! [`Api`]: answers calls from the node, the store folder and the
//! configuration file.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use data_encoding::BASE64;
use kimquy_catalog::{
  BlockEntry, CatalogId, CatalogKind, DirectoryEntry, KeyId, PublicKey, Record, RemovalReason,
  SigningKey,
};
use kimquy_content::ContentId;
use kimquy_node::{
  Arrived, CatalogDetails, CatalogEdit, CatalogKeys, Catalogs, ConfigEdit, ControlClient, Declared,
  FileInfo, FileSettings, Flow, Given, ListingInfo, NODE_KEY_FILE, NewRecovery, NodeConfig,
  NodeError, Reply, Request, SEARCH_FOLDER, Scope, Value, parse_license,
};
use kimquy_search::{Search, SearchIndex};
use serde::Serialize;
use serde_json::{Value as Json, json};
use tokio::sync::watch;

use crate::browse::browse;
use crate::call::{Arrivals, ArrivedFile, Destination, FileOnItsWay, GivenFile};
use crate::error::refused;
use crate::uploads::{NotTaken, Uploads};
use crate::{ApiError, Call, LicenseClaim, NewCatalog, NewFile, SearchFor, view};

/// How long a call waits for a node that starts.
const START_WAIT: Duration = Duration::from_secs(30);

/// Files per page of [`Call::Files`].
const PAGE: usize = 200;

/// Most files of one [`Call::CheckArrivals`].
const MOST_CHECKED: usize = 1000;

/// Most files of one [`Call::FinishUploads`], whose names fit in one request
/// to the node.
const MOST_ARRIVALS: usize = 100;

/// Most entries [`Call::Entries`] shows.
const ENTRIES: usize = 500;

/// Where a node keeps its files.
#[derive(Debug, Clone)]
pub struct Places {
  /// The store folder.
  pub store: PathBuf,
  /// The configuration file.
  pub config: PathBuf,
}

/// What a node is doing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
  tag = "state",
  rename_all = "camelCase",
  rename_all_fields = "camelCase"
)]
pub enum NodeState {
  /// It opens its store and joins the network.
  Starting,
  /// It runs; `external` when another program runs it.
  Running {
    /// Whether another program runs it.
    external: bool,
  },
  /// It stopped.
  Failed {
    /// Why.
    reason: String,
  },
}

/// Whether a changed setting is in effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Restart {
  /// The node restarts by itself.
  Done,
  /// Someone has to restart the node.
  Needed,
}

/// The program that runs the node, or that knows the one that runs.
pub trait Host: Send + Sync {
  /// What the node is doing.
  fn state(&self) -> NodeState;
  /// Has the node read its configuration file again.
  fn restart(&self) -> Restart;
  /// Changes each time an interface should look again; `None` when the host
  /// cannot tell.
  fn changes(&self) -> Option<watch::Receiver<u64>> {
    None
  }
  /// The program that runs the node was asked to restart it, so the node
  /// is away for a while and comes back.
  fn restarted_elsewhere(&self) {}
}

/// Answers the calls of an interface. Calls block, and some ask the network,
/// so they run on a thread that may wait.
#[derive(Clone)]
pub struct Api {
  pub(crate) places: Places,
  host: Arc<dyn Host>,
  pub(crate) uploads: Arc<Uploads>,
  /// Whether calls come over HTTP, which may be from anywhere.
  elsewhere: bool,
}

/// An identifier the interface wrote in hexadecimal.
fn id<T: FromStr>(text: &str, what: &str) -> Result<T, ApiError> {
  text
    .parse()
    .map_err(|_| refused(format!("{text} is not {what}")))
}

fn catalog_id(text: &str) -> Result<CatalogId, ApiError> {
  id(text, "a catalog ID, 64 hexadecimal digits")
}

fn key_id(text: &str) -> Result<KeyId, ApiError> {
  id(text, "a key ID, 64 hexadecimal digits")
}

/// A path on the node's machine. `~/` stands for the home folder of the
/// node's account.
pub(crate) fn path(text: &str) -> Result<PathBuf, ApiError> {
  let path = match text.strip_prefix("~/") {
    Some(rest) => std::env::home_dir()
      .ok_or_else(|| refused("this account has no home folder"))?
      .join(rest),
    None => PathBuf::from(text),
  };
  if path.is_absolute() {
    Ok(path)
  } else {
    Err(refused(format!("{text} is not a full path")))
  }
}

/// What a person gives to the node, as a path or as content.
fn given(file: GivenFile) -> Result<Given, ApiError> {
  Ok(match file {
    GivenFile::Path(file) => Given::File(path(&file)?),
    GivenFile::Content { data } => {
      let content = BASE64.decode(data.as_bytes());
      Given::Content(content.map_err(|_| refused("the file is not in base64"))?)
    }
  })
}

/// The next recovery key of a catalog: one the node writes to the new file
/// `out`, or else one made here, whose secret goes back in base64 to the
/// person alone. The node learns the KeyID of that one.
fn new_recovery(out: Option<String>) -> Result<(NewRecovery, Option<String>), ApiError> {
  if let Some(out) = out {
    return Ok((NewRecovery::File(path(&out)?), None));
  }
  let made = SigningKey::generate()?;
  let held = NewRecovery::Held {
    key: PublicKey::of(&made).id(),
    shown: false,
  };
  Ok((held, Some(BASE64.encode(&made.to_bytes()))))
}

fn option_value(name: &str, value: &Json) -> Result<Value, ApiError> {
  let wrong = || refused(format!("{name} cannot be {value}"));
  Ok(match value {
    Json::Null => Value::None,
    Json::Bool(on) => Value::Flag(*on),
    Json::Number(number) => Value::Number(number.as_u64().ok_or_else(wrong)?),
    Json::String(text) => Value::Text(text.clone()),
    Json::Array(items) => Value::List(
      items
        .iter()
        .map(|item| item.as_str().map(String::from).ok_or_else(wrong))
        .collect::<Result<_, _>>()?,
    ),
    Json::Object(_) => return Err(wrong()),
  })
}

/// The changes that set `options`, for `catalog` or the whole node.
fn option_edits(
  catalog: Option<&str>,
  options: &BTreeMap<String, Json>,
) -> Result<Vec<ConfigEdit>, ApiError> {
  let catalog = catalog.map(catalog_id).transpose()?;
  let edit = |(name, value): (&String, &Json)| {
    let value = option_value(name, value)?;
    Ok(ConfigEdit::Set(catalog, name.clone(), value))
  };
  options.iter().map(edit).collect()
}

/// Whether the node accepts what was checked, and why it does not.
fn verdict(refused: Option<ApiError>) -> Json {
  let why = refused.map(|error| match error {
    // Where the text came from is plain to the person who writes it.
    ApiError::Node(NodeError::Config(why)) => why,
    error => error.to_string(),
  });
  json!({ "ok": why.is_none(), "error": why })
}

impl Api {
  /// An interface to the node `host` runs at `places`.
  pub fn new(places: Places, host: Arc<dyn Host>) -> Self {
    let uploads = Arc::new(Uploads::new(&places.store));
    Self {
      places,
      host,
      uploads,
      elsewhere: false,
    }
  }

  /// The same interface for calls that come over HTTP. They cannot change the
  /// options that only a person on the node's machine may change.
  #[cfg(feature = "http")]
  pub(crate) fn over_http(self) -> Self {
    Self {
      elsewhere: true,
      ..self
    }
  }

  /// Changes each time an interface should look again.
  #[cfg(feature = "http")]
  pub(crate) fn changes(&self) -> Option<watch::Receiver<u64>> {
    self.host.changes()
  }

  /// Whether the configuration file lets the web interface open a shell of
  /// this machine, as the file is now.
  pub(crate) fn terminal(&self) -> Result<bool, ApiError> {
    Ok(self.config()?.web_terminal()?)
  }

  /// Adds `piece` to the file `id`, which [`Call::OpenUpload`] began and of
  /// which `at` bytes must be here, and returns how many are here then.
  pub fn add_piece(&self, id: &str, at: u64, piece: &[u8]) -> Result<u64, NotTaken> {
    self.uploads.add(id, at, piece)
  }

  /// Where the node keeps its files.
  pub fn places(&self) -> &Places {
    &self.places
  }

  /// Answers `call`.
  pub fn call(&self, call: Call) -> Result<Json, ApiError> {
    match call {
      Call::State => Ok(json!({
        "node": self.host.state(),
        "store": self.places.store.to_string_lossy(),
        "config": self.places.config.to_string_lossy(),
        "version": kimquy_node::VERSION,
      })),
      Call::Overview => match self.ask(&Request::Overview)? {
        Reply::Overview(overview) => Ok(view::overview(&overview)),
        _ => Err(unexpected()),
      },
      Call::FileTransfers { with } => {
        let with = with.map(|peer| peer.parse()).transpose()?;
        match self.ask(&Request::FileTransfers { with })? {
          Reply::FileTransfers(transfers) => Ok(transfers.iter().map(view::transfer).collect()),
          _ => Err(unexpected()),
        }
      }
      Call::Names => match self.ask(&Request::Names)? {
        Reply::Names(names) => Ok(view::names(&names)),
        _ => Err(unexpected()),
      },
      Call::Seeds => match self.ask(&Request::Seeds)? {
        Reply::Seeds(seeds) => Ok(seeds.iter().map(view::seed).collect()),
        _ => Err(unexpected()),
      },
      Call::NetworkMap => match self.ask(&Request::NetworkMap)? {
        Reply::NetworkMap(map) => Ok(view::network_map(&map)),
        _ => Err(unexpected()),
      },
      Call::FileTransfer { content, flow } => {
        let content = content_id(&content)?;
        let flow = Flow::from_name(&flow)
          .ok_or_else(|| refused(format!("{flow} is no kind of transfer")))?;
        match self.ask(&Request::FileTransfer { content, flow })? {
          Reply::FileTransfer(details) => {
            Ok(details.map_or(Json::Null, |details| view::transfer_details(&details)))
          }
          _ => Err(unexpected()),
        }
      }
      Call::Status { catalog } => {
        let catalog = catalog_id(&catalog)?;
        match self.ask(&Request::Status { catalog })? {
          Reply::Status(status) => Ok(view::status(&status)),
          _ => Err(unexpected()),
        }
      }
      Call::Files { catalog, after } => self.files(catalog_id(&catalog)?, after.as_deref()),
      Call::CatalogFolder {
        catalog,
        path,
        skip,
      } => self.catalog_folder(catalog_id(&catalog)?, path, skip),
      Call::Listed => self.listed(),
      Call::Needs => match self.ask(&Request::Needs)? {
        Reply::Needs(needs) => Ok(needs.iter().map(view::need).collect()),
        _ => Err(unexpected()),
      },
      Call::Search(search) => self.search(search),
      Call::Options { catalog } => {
        let catalog = catalog.as_deref().map(catalog_id).transpose()?;
        let scope = catalog.map_or(Scope::Global, Scope::Catalog);
        let config = self.config()?;
        let shown = config.show(scope)?;
        Ok(
          shown
            .iter()
            .map(|(name, value, origin)| {
              let blocked = self.why_not_switched(catalog, name, value);
              view::option(
                name,
                value,
                *origin,
                config.default_of(name).as_ref(),
                blocked.as_deref(),
              )
            })
            .collect(),
        )
      }
      Call::Restart => self.restart(),
      Call::CheckOptions { catalog, options } => {
        let checked =
          option_edits(catalog.as_deref(), &options).and_then(|edits| self.check_edits(&edits));
        Ok(verdict(checked.err()))
      }
      Call::SetOptions { catalog, options } => {
        self.change(&option_edits(catalog.as_deref(), &options)?)
      }
      Call::ConfigText => Ok(json!({
        "path": self.places.config.to_string_lossy(),
        "text": NodeConfig::text(&self.places.config)?,
      })),
      Call::CheckConfig { text } => Ok(verdict(self.check_text(&text).err())),
      Call::WriteConfig { text } => {
        self.check_text(&text)?;
        NodeConfig::replace(&self.places.config, &text)?;
        self.apply()
      }
      Call::Follow { catalog, space } => {
        self.change(&[ConfigEdit::Follow(catalog_id(&catalog)?, space)])
      }
      Call::Unfollow { catalog } => self.change(&[ConfigEdit::Unfollow(catalog_id(&catalog)?)]),
      Call::CreateCatalog(new) => self.create_catalog(new),
      Call::PublishFile(new) => self.publish_file(new),
      Call::CheckArrivals { to, files } => self.check_arrivals(to, &files),
      Call::OpenUpload { key, size } => self.uploads.open(&key, size),
      Call::DropUpload { id } => {
        self.uploads.discard(&id)?;
        Ok(json!({}))
      }
      Call::FinishUploads(arrivals) => self.finish_uploads(arrivals),
      Call::UploadJob { job } => self.uploads.job(&job),
      Call::Details { catalog } => {
        let details = CatalogDetails::read(&self.places.store, catalog_id(&catalog)?)?
          .ok_or_else(|| refused("no node that has the catalog answered yet"))?;
        Ok(view::details(&details))
      }
      Call::Entries { catalog } => self.entries(catalog_id(&catalog)?),
      Call::EditCatalog(edited) => self.sign(Request::EditCatalog {
        catalog: catalog_id(&edited.catalog)?,
        edit: CatalogEdit {
          name: edited.name,
          contact: edited.contact,
          description: edited.description,
          homepage: edited.homepage,
          languages: edited.languages,
          defaults: Default::default(),
        },
      }),
      Call::SignerKey { catalog } => {
        let catalog = catalog_id(&catalog)?;
        match self.ask(&Request::SignerKey { catalog })? {
          Reply::Key(key) => Ok(json!({ "key": key.to_string() })),
          _ => Err(unexpected()),
        }
      }
      Call::AddSigner {
        catalog,
        key,
        label,
      } => self.sign(Request::AddSigner {
        catalog: catalog_id(&catalog)?,
        key: key_id(&key)?,
        label,
      }),
      Call::RevokeSigner {
        catalog,
        key,
        discard,
      } => self.sign(Request::RevokeSigner {
        catalog: catalog_id(&catalog)?,
        key: key_id(&key)?,
        discard,
      }),
      Call::Review { catalog } => {
        let catalog = catalog_id(&catalog)?;
        match self.ask(&Request::Review { catalog })? {
          Reply::Waiting(waiting) => Ok(view::waiting(&waiting)),
          _ => Err(unexpected()),
        }
      }
      Call::Approve {
        catalog,
        version,
        files,
      } => {
        let request = Request::Approve {
          catalog: catalog_id(&catalog)?,
          // A version is a hash, written as a CatalogID is.
          version: Some(catalog_id(&version)?.0),
          files: files
            .iter()
            .map(|file| content_id(file))
            .collect::<Result<_, _>>()?,
        };
        match self.ask(&request)? {
          Reply::Approved(count) => Ok(json!({ "approved": count })),
          _ => Err(unexpected()),
        }
      }
      Call::RequestOwner {
        catalog,
        out,
        recovery_out,
      } => {
        let (next_recovery, made) = new_recovery(recovery_out)?;
        let request = Request::RequestOwner {
          catalog: catalog_id(&catalog)?,
          out: out.as_deref().map(path).transpose()?,
          next_recovery,
        };
        match self.ask(&request)? {
          Reply::Requested(key, request) => Ok(json!({
            "key": key.to_string(),
            "request": BASE64.encode(&request),
            "recoveryKey": made,
          })),
          _ => Err(unexpected()),
        }
      }
      Call::TransferOwner {
        catalog,
        request,
        key,
        recovery,
      } => self.sign(Request::TransferOwner {
        catalog: catalog_id(&catalog)?,
        request: given(request)?,
        key: key_id(&key)?,
        recovery: given(recovery)?,
      }),
      Call::RecoverCatalog {
        catalog,
        recovery,
        recovery_out,
      } => {
        let (next_recovery, made) = new_recovery(recovery_out)?;
        self.sign(Request::RecoverCatalog {
          catalog: catalog_id(&catalog)?,
          recovery: given(recovery)?,
          next_recovery,
        })?;
        Ok(json!({ "signed": true, "recoveryKey": made }))
      }
      Call::Keys => {
        let keys = CatalogKeys::list(&self.places.store)?;
        Ok(json!({
          "nodeKey": self.places.store.join(NODE_KEY_FILE).to_string_lossy(),
          "catalogs": keys.iter().map(view::catalog_keys).collect::<Vec<_>>(),
        }))
      }
      Call::CheckRecoveryKey { catalog, recovery } => {
        let catalog = catalog_id(&catalog)?;
        CatalogKeys::check_recovery_key(&self.places.store, catalog, given(recovery)?)?;
        Ok(json!({ "checked": true }))
      }
      Call::Browse { path: at } => {
        let at = at.filter(|at| !at.trim().is_empty());
        browse(at.as_deref().map(path).transpose()?)
      }
      Call::Terminal => Ok(json!({
        "enabled": self.terminal()?,
        "config": self.places.config.to_string_lossy(),
      })),
      Call::ListCatalog {
        directory,
        catalog,
        name,
        description,
      } => self.sign(Request::ListCatalog {
        directory: catalog_id(&directory)?,
        catalog: catalog_id(&catalog)?,
        info: ListingInfo { name, description },
      }),
      Call::UnlistCatalog { directory, catalog } => self.sign(Request::UnlistCatalog {
        directory: catalog_id(&directory)?,
        catalog: catalog_id(&catalog)?,
      }),
      Call::Block {
        blocklist,
        content,
        reason,
        note,
      } => self.sign(Request::Block {
        blocklist: catalog_id(&blocklist)?,
        content: content_id(&content)?,
        reason: RemovalReason::from_name(&reason)?,
        note,
      }),
      Call::Unblock { blocklist, content } => self.sign(Request::Unblock {
        blocklist: catalog_id(&blocklist)?,
        content: content_id(&content)?,
      }),
      Call::UnpublishFile {
        catalog,
        content,
        reason,
      } => self.sign(Request::Unpublish {
        catalog: catalog_id(&catalog)?,
        content: content_id(&content)?,
        reason: RemovalReason::from_name(&reason)?,
        note: None,
      }),
      Call::Folders => match self.ask(&Request::FolderStatus)? {
        Reply::Folders(folders) => Ok(folders.iter().map(view::folder).collect()),
        _ => Err(unexpected()),
      },
      Call::AddFolder {
        path: folder,
        catalog,
        claim,
        into,
      } => {
        let folder = path(&folder)?;
        let settings = claim.map(claimed).transpose()?.unwrap_or_default();
        self.change(&[
          ConfigEdit::AddFolder(folder.clone(), catalog_id(&catalog)?),
          ConfigEdit::FolderInto(folder.clone(), into),
          ConfigEdit::FolderLicense(folder, settings),
        ])
      }
      Call::PlaceFolder { path: folder, into } => {
        self.change(&[ConfigEdit::FolderInto(path(&folder)?, into)])
      }
      Call::FolderInside {
        folder,
        path: inside,
      } => {
        let request = Request::FolderInside {
          folder: path(&folder)?,
          name: inside,
        };
        match self.ask(&request)? {
          Reply::FolderInside(inside) => Ok(view::folder_inside(&inside)),
          _ => Err(unexpected()),
        }
      }
      Call::DeclareLicense {
        folder,
        paths,
        claim,
        replace,
      } => self.declare(path(&folder)?, paths, claim, replace),
      Call::FileRoots => self.file_roots(),
      Call::ListFiles { root, path, skip } => self.list_files(&root, path, skip),
      Call::MakeFolder { root, path } => self.make_folder(&root, path),
      Call::RenameFile { root, path, name } => self.rename_file(&root, path, name),
      Call::MeasureFiles { root, paths } => self.measure_files(&root, paths),
      Call::MoveFiles {
        root,
        paths,
        to,
        attempt,
      } => self.move_files(&root, paths, &to, &attempt),
      Call::DeleteFiles {
        root,
        paths,
        attempt,
      } => self.delete_files(&root, paths, &attempt),
      Call::RemoveFolder { path: folder } => {
        self.change(&[ConfigEdit::RemoveFolder(path(&folder)?)])
      }
    }
  }

  /// Writes the file `content` to `out`, which must not exist. Every byte is
  /// checked before `out` appears.
  pub fn read(&self, content: &str, out: &Path) -> Result<(), ApiError> {
    let content = content_id(content)?;
    let out = out.to_path_buf();
    match self.ask(&Request::Read { content, out })? {
      Reply::Read(_) => Ok(()),
      _ => Err(unexpected()),
    }
  }

  /// The record of the file `content` in the catalogs on this machine.
  pub fn record(&self, content: &str) -> Result<Record, ApiError> {
    let content = content_id(content)?;
    let catalogs = Catalogs::open(&self.places.store)?;
    for catalog in catalogs.known()? {
      if kind_of(&catalogs, &catalog)? == Some(CatalogKind::Content)
        && let Ok(Some((_, view))) = catalogs.view::<Record>(&catalog)
        && let Some(visible) = view.get(&content.0)
      {
        return Ok(visible.entry.clone());
      }
    }
    Err(refused("no catalog on this node lists the file"))
  }

  /// Sends `request` to the node, waiting for one that starts.
  pub(crate) fn ask(&self, request: &Request) -> Result<Reply, ApiError> {
    let latest = Instant::now() + START_WAIT;
    loop {
      if let Some(node) = ControlClient::connect(&self.places.store)? {
        return Ok(node.send(request)?);
      }
      if let NodeState::Failed { reason } = self.host.state() {
        return Err(refused(format!("the node stopped: {reason}")));
      }
      if Instant::now() > latest {
        return Err(refused("the node is still starting; try again in a moment"));
      }
      std::thread::sleep(Duration::from_millis(100));
    }
  }

  pub(crate) fn config(&self) -> Result<NodeConfig, NodeError> {
    NodeConfig::load(&self.places.config)
  }

  /// Whether the configuration file may get `edits`.
  fn check_edits(&self, edits: &[ConfigEdit]) -> Result<(), ApiError> {
    self.may_become(&NodeConfig::check_edits(&self.places.config, edits)?)
  }

  /// Whether the configuration file may be replaced with `text`.
  fn check_text(&self, text: &str) -> Result<(), ApiError> {
    self.may_become(&NodeConfig::parse(text)?)
  }

  /// Refuses a configuration that changes, from elsewhere, what only a person
  /// on this machine may change. It compares what the files mean, so it does
  /// not matter how they are written.
  fn may_become(&self, new: &NodeConfig) -> Result<(), ApiError> {
    if !self.elsewhere {
      return Ok(());
    }
    // A file that cannot be read sets nothing, and may be put right from here.
    let changed = self.config().unwrap_or_default().on_machine_changes(new)?;
    if changed.is_empty() {
      return Ok(());
    }
    Err(refused(format!(
      "{} is changed on the node's machine alone, in {}",
      changed.join(", "),
      self.places.config.display()
    )))
  }

  fn change(&self, edits: &[ConfigEdit]) -> Result<Json, ApiError> {
    self.check_edits(edits)?;
    NodeConfig::edit(&self.places.config, edits)?;
    self.apply()
  }

  /// Has the node run with the configuration file as it is now: a running
  /// node takes it at once, except the options it reads as it starts, which
  /// wait until someone restarts it; a node that does not run is started.
  /// Answers how the change took effect: `live`, `restarting` when the node
  /// starts, or `restartNeeded`, with the options that wait for a restart.
  fn apply(&self) -> Result<Json, ApiError> {
    let reloaded = match ControlClient::connect(&self.places.store)? {
      Some(node) => match node.send(&Request::Reload {
        config: self.places.config.clone(),
      })? {
        Reply::Reloaded(restart) => Some(restart),
        _ => return Err(unexpected()),
      },
      // A node that starts reads the file as it is now.
      None => None,
    };
    let effect = match &reloaded {
      Some(restart) if restart.is_empty() => "live",
      Some(_) => "restartNeeded",
      None => match self.host.restart() {
        Restart::Needed => "restartNeeded",
        Restart::Done => "restarting",
      },
    };
    let restart = reloaded.unwrap_or_default();
    Ok(json!({ "effect": effect, "restart": restart }))
  }

  /// Why the node would refuse the on-off option `name` turned the other
  /// way, so the interface can show the switch as one that cannot move.
  /// `None` for an option that is not on-off or that may be switched.
  fn why_not_switched(
    &self,
    catalog: Option<CatalogId>,
    name: &str,
    value: &Value,
  ) -> Option<String> {
    let Value::Flag(on) = value else {
      return None;
    };
    let switched = ConfigEdit::Set(catalog, name.to_string(), Value::Flag(!on));
    self.check_edits(&[switched]).err().map(|e| e.to_string())
  }

  /// Stops the node and starts it again: the host restarts a node it runs,
  /// and the program that runs any other node is asked to.
  fn restart(&self) -> Result<Json, ApiError> {
    if self.host.restart() == Restart::Needed {
      let node = ControlClient::connect(&self.places.store)?
        .ok_or_else(|| refused("no node runs on this store"))?;
      match node.send(&Request::Restart)? {
        Reply::Restarting => self.host.restarted_elsewhere(),
        _ => return Err(unexpected()),
      }
    }
    Ok(json!({ "effect": "restarting", "restart": [] }))
  }

  fn files(&self, catalog: CatalogId, after: Option<&str>) -> Result<Json, ApiError> {
    let after = match after {
      Some(after) => Some((catalog, content_id(after)?)),
      None => None,
    };
    let request = Request::StoreList {
      catalog: Some(catalog),
      after,
    };
    let Reply::Listing(listing) = self.ask(&request)? else {
      return Err(unexpected());
    };
    let more = listing.more || listing.files.len() > PAGE;
    let page = &listing.files[..listing.files.len().min(PAGE)];
    let next = page
      .last()
      .filter(|_| more)
      .map(|file| file.content.to_string());
    let files: Vec<Json> = page.iter().map(view::file).collect();
    Ok(json!({ "files": files, "next": next }))
  }

  fn catalog_folder(&self, catalog: CatalogId, path: String, skip: u64) -> Result<Json, ApiError> {
    let request = Request::CatalogFolder {
      catalog,
      path,
      skip,
    };
    let Reply::CatalogFolder(folder) = self.ask(&request)? else {
      return Err(unexpected());
    };
    Ok(view::catalog_folder(&folder, skip))
  }

  fn listed(&self) -> Result<Json, ApiError> {
    let followed: BTreeSet<CatalogId> = self.config()?.subscriptions().into_iter().collect();
    let catalogs = Catalogs::open(&self.places.store)?;
    let mut listed: BTreeMap<CatalogId, Json> = BTreeMap::new();
    for directory in catalogs.known()? {
      if kind_of(&catalogs, &directory)? != Some(CatalogKind::Directory) {
        continue;
      }
      let Ok(Some((verified, view))) = catalogs.view::<DirectoryEntry>(&directory) else {
        continue;
      };
      for (_, visible) in view.iter() {
        let entry = &visible.entry;
        listed.entry(entry.catalog).or_insert_with(|| {
          json!({
            "id": entry.catalog.to_string(),
            "name": entry.name,
            "description": entry.description,
            "languages": entry.languages,
            "homepage": entry.homepage,
            "directory": verified.header.name,
            "followed": followed.contains(&entry.catalog),
          })
        });
      }
    }
    Ok(listed.into_values().collect())
  }

  fn search(&self, search: SearchFor) -> Result<Json, ApiError> {
    let folder = self.places.store.join(SEARCH_FOLDER);
    if !folder.exists() {
      return Ok(json!([]));
    }
    let hits = SearchIndex::open_read_only(&folder)?.search(&Search {
      text: search.text,
      catalog: search.catalog.as_deref().map(catalog_id).transpose()?,
      license: search.license,
      media_type: search.media_type,
      catalogs: search.catalogs,
      limit: 50,
      ..Search::default()
    })?;
    Ok(hits.iter().map(view::hit).collect())
  }

  fn create_catalog(&self, new: NewCatalog) -> Result<Json, ApiError> {
    let (recovery, made) = match (new.recovery, new.recovery_out) {
      (Some(_), Some(_)) => {
        return Err(refused(
          "a catalog gets a recovery key made before or a new one, not both",
        ));
      }
      (Some(kept), None) => {
        let held = NewRecovery::Held {
          key: given(kept)?.key_id()?,
          shown: true,
        };
        (held, None)
      }
      (None, out) => new_recovery(out)?,
    };
    let request = Request::CreateCatalog {
      kind: CatalogKind::from_name(&new.kind)?,
      name: new.name,
      contact: new.contact,
      defaults: Default::default(),
      recovery,
    };
    match self.ask(&request)? {
      Reply::Catalog(catalog) => Ok(json!({ "id": catalog.to_string(), "recoveryKey": made })),
      _ => Err(unexpected()),
    }
  }

  /// Has the node sign a change to a catalog.
  fn sign(&self, request: Request) -> Result<Json, ApiError> {
    match self.ask(&request)? {
      Reply::Catalog(_) | Reply::Removed => Ok(json!({ "signed": true })),
      _ => Err(unexpected()),
    }
  }

  /// The first entries of a directory or a blocklist, and how many it has.
  fn entries(&self, catalog: CatalogId) -> Result<Json, ApiError> {
    let catalogs = Catalogs::open(&self.places.store)?;
    let (total, entries): (usize, Vec<Json>) =
      if let Some((_, view)) = catalogs.view::<DirectoryEntry>(&catalog)? {
        let shown = view.iter().take(ENTRIES).map(|(_, visible)| {
          let entry = &visible.entry;
          json!({
            "id": entry.catalog.to_string(),
            "name": entry.name,
            "about": entry.description,
          })
        });
        (view.len(), shown.collect())
      } else if let Some((_, view)) = catalogs.view::<BlockEntry>(&catalog)? {
        let shown = view.iter().take(ENTRIES).map(|(_, visible)| {
          let entry = &visible.entry;
          json!({
            "id": entry.content_id.to_string(),
            "name": entry.reason.name(),
            "about": entry.note,
          })
        });
        (view.len(), shown.collect())
      } else {
        (0, Vec::new())
      };
    Ok(json!({ "total": total, "entries": entries }))
  }

  /// Declares the license of `names` in the publish folder `folder`. That of
  /// the whole folder, an empty name, is in the configuration file.
  fn declare(
    &self,
    folder: PathBuf,
    names: Vec<String>,
    claim: Option<LicenseClaim>,
    replace: bool,
  ) -> Result<Json, ApiError> {
    let settings = claim.map(claimed).transpose()?;
    let (whole, names): (Vec<_>, Vec<_>) = names.into_iter().partition(String::is_empty);
    let whole = !whole.is_empty();
    if whole {
      let all = settings.clone().unwrap_or_default();
      self.change(&[ConfigEdit::FolderLicense(folder.clone(), all)])?;
    }
    let mut changed = Declared::default();
    let mut ask = |names, settings, replace| {
      let request = Request::Declare {
        folder: folder.clone(),
        names,
        settings,
        replace,
      };
      let Reply::Declared(declared) = self.ask(&request)? else {
        return Err(unexpected());
      };
      changed.files += declared.files;
      changed.folders += declared.folders;
      changed.sidecars.total += declared.sidecars.total;
      changed.sidecars.first.extend(declared.sidecars.first);
      Ok(())
    };
    if whole {
      ask(vec![String::new()], None, replace)?;
    }
    if !names.is_empty() {
      ask(names, settings, replace)?;
    }
    Ok(view::declared(&changed))
  }

  /// What is at the path of each file already: `same` for a file of the same
  /// size, `other` for any other, and `free` for none.
  fn check_arrivals(&self, to: Destination, files: &[FileOnItsWay]) -> Result<Json, ApiError> {
    if files.len() > MOST_CHECKED {
      return Err(refused(format!(
        "at most {MOST_CHECKED} files are checked at once"
      )));
    }
    let answer = |there: Option<u64>, size: u64| match there {
      None => "free",
      Some(there) if there == size => "same",
      Some(_) => "other",
    };
    match to {
      Destination::Catalog { id, folder } => {
        let catalogs = Catalogs::open(&self.places.store)?;
        let mut sizes: BTreeMap<String, u64> = BTreeMap::new();
        if let Some((_, view)) = catalogs.view::<Record>(&catalog_id(&id)?)? {
          for (_, visible) in view.iter() {
            sizes.insert(visible.entry.path.clone(), visible.entry.size);
          }
        }
        let there = |file: &FileOnItsWay| sizes.get(&into(&folder, &file.name)).copied();
        Ok(
          files
            .iter()
            .map(|f| Json::from(answer(there(f), f.size)))
            .collect(),
        )
      }
      Destination::PublishFolder { path: to, folder } => {
        let root = path(&to)?;
        let there = |file: &FileOnItsWay| {
          let name = into(&folder, &file.name);
          let plain = Path::new(&name)
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
          let there = std::fs::symlink_metadata(root.join(&name)).ok();
          there.filter(|_| plain).map(|there| {
            if there.is_file() {
              there.len()
            } else {
              // A folder of that name is no file of any size.
              u64::MAX
            }
          })
        };
        Ok(
          files
            .iter()
            .map(|f| Json::from(answer(there(f), f.size)))
            .collect(),
        )
      }
      Destination::Folder { path: root, folder } => {
        let (roots, root) = (self.roots()?, path(&root)?);
        let there = |file: &FileOnItsWay| {
          let at = roots.find(&root, &into(&folder, &file.name)).ok()?;
          let there = std::fs::metadata(at).ok()?;
          // A folder of that name is no file of any size.
          Some(if there.is_file() {
            there.len()
          } else {
            u64::MAX
          })
        };
        Ok(
          files
            .iter()
            .map(|f| Json::from(answer(there(f), f.size)))
            .collect(),
        )
      }
    }
  }

  /// Has the node take in files that arrived, while the caller asks for the
  /// answer now and then.
  fn finish_uploads(&self, arrivals: Arrivals) -> Result<Json, ApiError> {
    if arrivals.files.len() > MOST_ARRIVALS {
      return Err(refused(format!(
        "at most {MOST_ARRIVALS} files are published at once"
      )));
    }
    let (what, count) = (format!("{arrivals:?}"), arrivals.files.len());
    self.work(&what, count, move |api| api.take_arrivals(arrivals))
  }

  /// Begins `work` on `count` files, which answers what became of each, and
  /// answers the id of its job at once. The same `what` asked again, after an
  /// answer was lost, is the same job.
  pub(crate) fn work(
    &self,
    what: &str,
    count: usize,
    work: impl FnOnce(&Self) -> Result<Json, ApiError> + Send + 'static,
  ) -> Result<Json, ApiError> {
    let job = ContentId::of_reader(what.as_bytes())?.to_string();
    if self.uploads.begin(&job) {
      let (api, job) = (self.clone(), job.clone());
      std::thread::spawn(move || {
        let answer = work(&api).unwrap_or_else(|e| {
          let error = json!({ "error": e.to_string() });
          vec![error; count].into()
        });
        api.uploads.end(&job, answer);
      });
    }
    Ok(json!({ "job": job }))
  }

  /// Publishes files that arrived, or puts them into a publish folder, and
  /// answers what became of each.
  fn take_arrivals(&self, arrivals: Arrivals) -> Result<Json, ApiError> {
    let settings = arrivals.claim.map(claimed).transpose()?;
    // A file that did not arrive whole leaves the others alone.
    let mut answers = Vec::with_capacity(arrivals.files.len());
    let mut whole = Vec::new();
    for file in arrivals.files {
      match self.uploads.arrived(&file.id, file.size) {
        Ok(path) => {
          whole.push((path, file));
          answers.push(None);
        }
        Err(e) => answers.push(Some(e.to_string())),
      }
    }
    let request = match arrivals.to {
      Destination::Catalog { id, folder } => {
        let settings = settings.ok_or_else(|| refused("files need a license"))?;
        let license = settings
          .license()?
          .ok_or_else(|| refused("files need a license"))?;
        let info = |file: ArrivedFile| {
          let own_name = file.name.rsplit('/').next().unwrap_or_default().to_string();
          FileInfo {
            path: into(&folder, &file.name),
            title: file.title.unwrap_or(own_name),
            media_type: None,
            license: license.clone(),
            attribution: settings.attribution.clone(),
            sources: vec![],
          }
        };
        Request::PublishArrived {
          catalog: catalog_id(&id)?,
          replace: arrivals.replace,
          files: whole
            .into_iter()
            .map(|(path, file)| (path, info(file)))
            .collect(),
        }
      }
      Destination::PublishFolder { path: to, folder } => Request::TakeIn {
        folder: path(&to)?,
        files: whole
          .into_iter()
          .map(|(path, file)| (path, into(&folder, &file.name)))
          .collect(),
        settings,
      },
      Destination::Folder { path: to, folder } => {
        if settings.is_some() {
          return Err(refused(
            "only files that are published get a license, and this is no publish folder",
          ));
        }
        Request::PutFiles {
          root: path(&to)?,
          files: whole
            .into_iter()
            .map(|(path, file)| (path, into(&folder, &file.name)))
            .collect(),
        }
      }
    };
    let Reply::Arrived(arrived) = self.ask(&request)? else {
      return Err(unexpected());
    };
    let mut arrived = arrived.into_iter();
    let answers = answers.into_iter().map(|missing| {
      let one = match missing {
        Some(error) => Err(error),
        None => arrived
          .next()
          .unwrap_or_else(|| Err("the node did not tell".into())),
      };
      match one {
        Ok(Arrived::Published(content)) => json!({ "content": content.to_string() }),
        Ok(Arrived::Placed) => json!({}),
        Ok(Arrived::There(path)) => json!({ "there": path }),
        Err(error) => json!({ "error": error }),
      }
    });
    Ok(answers.collect())
  }

  fn publish_file(&self, new: NewFile) -> Result<Json, ApiError> {
    let file = path(&new.file)?;
    let claim = new.claim;
    let name = file
      .file_name()
      .and_then(|name| name.to_str())
      .ok_or_else(|| refused("the file has no usable name"))?
      .to_string();
    let request = Request::Publish {
      catalog: catalog_id(&new.catalog)?,
      info: FileInfo {
        path: match new.folder.trim_matches('/') {
          "" => name.clone(),
          folder => format!("{folder}/{name}"),
        },
        title: new.title.unwrap_or(name),
        media_type: None,
        license: parse_license(&claim.license, claim.basis, claim.jurisdictions)?,
        attribution: claim.attribution,
        sources: vec![],
      },
      file,
    };
    match self.ask(&request)? {
      Reply::Content(content) => Ok(json!({ "content": content.to_string() })),
      _ => Err(unexpected()),
    }
  }
}

/// The path of `name` in the folder `folder` of a destination.
fn into(folder: &str, name: &str) -> String {
  match folder.trim_matches('/') {
    "" => name.to_string(),
    folder => format!("{folder}/{name}"),
  }
}

/// The settings a claim makes, once it is whole.
fn claimed(claim: LicenseClaim) -> Result<FileSettings, ApiError> {
  let settings = FileSettings {
    license: Some(claim.license),
    basis: claim.basis,
    jurisdictions: Some(claim.jurisdictions).filter(|codes| !codes.is_empty()),
    attribution: claim.attribution,
    ..FileSettings::default()
  };
  settings.license()?;
  Ok(settings)
}

fn content_id(text: &str) -> Result<ContentId, ApiError> {
  id(text, "a file ID, 64 hexadecimal digits")
}

fn kind_of(catalogs: &Catalogs, catalog: &CatalogId) -> Result<Option<CatalogKind>, ApiError> {
  let Some(head) = catalogs.head(catalog)? else {
    return Ok(None);
  };
  Ok(Some(head.verify()?.0.header.kind))
}

pub(crate) fn unexpected() -> ApiError {
  refused("the node sent an answer this program does not know")
}
