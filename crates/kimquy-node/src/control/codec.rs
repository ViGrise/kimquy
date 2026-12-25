//! Encoding and decoding of control requests, replies and frames.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use ciborium::Value;
use kimquy_catalog::{CatalogId, CatalogKind, KeyId, PublisherParams, RemovalReason};
use kimquy_content::ContentId;
use kimquy_content::cbor::{
  CborError, Fields, MapBuilder, as_text, canonical_bytes, decode_canonical,
};

use super::transfers::{
  decode_details, decode_flow, decode_map, decode_names_of, decode_seeds, decode_transfers,
  encode_details, encode_map, encode_names_of, encode_seeds, encode_transfers,
};
use super::{arrivals, folders};
use crate::locate::Location;
use crate::{
  Activity, Alert, CatalogEdit, CatalogFolder, CatalogOverview, CatalogStatus, Event, FileStatus,
  Files, Given, HolderStanding, HolderStatus, Imported, Listing, ListingInfo, Need, NewRecovery,
  NodeError, Overview, ReadReport, Reply, Request, Spread, StoredFile, Subfolder, Waiting,
  WaitingFile,
};
use kimquy_net::Route;
use kimquy_store::ReindexReport;

/// Version of the control protocol, sent with every request.
const VERSION: u64 = 1;
const MAX_FRAME: u32 = 1 << 20;
pub(super) const COOKIE_LEN: usize = 32;

pub(super) fn invalid(message: impl Into<String>) -> NodeError {
  NodeError::Control(message.into())
}

pub(super) fn path_text(path: &Path) -> Result<&str, NodeError> {
  path
    .to_str()
    .ok_or_else(|| invalid(format!("{} is not valid UTF-8", path.display())))
}

/// Paths in a request are read and written by the node, whose working folder
/// differs from the command's, so only absolute paths are accepted.
pub(super) fn absolute(text: String) -> Result<PathBuf, NodeError> {
  let path = PathBuf::from(text);
  if !path.is_absolute() {
    return Err(invalid(format!(
      "{} is not an absolute path",
      path.display()
    )));
  }
  Ok(path)
}

/// A path as text, or content as bytes.
fn given_value(given: &Given) -> Result<Value, NodeError> {
  Ok(match given {
    Given::File(path) => path_text(path)?.into(),
    Given::Content(bytes) => Value::Bytes(bytes.clone()),
  })
}

fn read_given(value: Value) -> Result<Given, NodeError> {
  match value {
    Value::Text(path) => Ok(Given::File(absolute(path)?)),
    Value::Bytes(bytes) => Ok(Given::Content(bytes)),
    _ => Err(invalid("a file is a path or its content")),
  }
}

/// The path of a new file as text, or a key held elsewhere as its KeyID and
/// whether it was shown.
fn new_recovery_value(recovery: &NewRecovery) -> Result<Value, NodeError> {
  Ok(match recovery {
    NewRecovery::File(path) => path_text(path)?.into(),
    NewRecovery::Held { key, shown } => {
      Value::Array(vec![Value::Bytes(key.0.to_vec()), Value::Bool(*shown)])
    }
  })
}

fn read_new_recovery(value: Value) -> Result<NewRecovery, NodeError> {
  let wrong = || invalid("a recovery key is a path or a KeyID");
  match value {
    Value::Text(path) => Ok(NewRecovery::File(absolute(path)?)),
    Value::Array(held) => match <[Value; 2]>::try_from(held) {
      Ok([Value::Bytes(key), Value::Bool(shown)]) => Ok(NewRecovery::Held {
        key: KeyId(key.try_into().map_err(|_| wrong())?),
        shown,
      }),
      _ => Err(wrong()),
    },
    _ => Err(wrong()),
  }
}

pub(super) fn encode_request(
  cookie: &[u8; COOKIE_LEN],
  request: &Request,
) -> Result<Vec<u8>, NodeError> {
  let map = MapBuilder::new().uint("v", VERSION).bytes("cookie", cookie);
  let map = match request {
    Request::CreateCatalog {
      kind,
      name,
      contact,
      defaults,
      recovery,
    } => map
      .text("op", "create-catalog")
      .text("kind", kind.name())
      .text("name", name)
      .text("contact", contact)
      .value("defaults", defaults.encode()?)
      .value("recovery", new_recovery_value(recovery)?),
    Request::EditCatalog { catalog, edit } => {
      let text = |text: &Option<String>| text.clone().map(Value::Text);
      map
        .text("op", "edit-catalog")
        .bytes("catalog", &catalog.0)
        .opt("name", text(&edit.name))
        .opt("contact", text(&edit.contact))
        .opt("description", text(&edit.description))
        .opt("homepage", text(&edit.homepage))
        .opt(
          "languages",
          edit
            .languages
            .as_ref()
            .map(|all| Value::Array(all.iter().cloned().map(Value::Text).collect())),
        )
        .value("defaults", edit.defaults.encode()?)
    }
    Request::SignerKey { catalog } => map.text("op", "signer-key").bytes("catalog", &catalog.0),
    Request::AddSigner {
      catalog,
      key,
      label,
    } => map
      .text("op", "add-signer")
      .bytes("catalog", &catalog.0)
      .bytes("key", &key.0)
      .text("label", label),
    Request::RevokeSigner {
      catalog,
      key,
      discard,
    } => map
      .text("op", "revoke-signer")
      .bytes("catalog", &catalog.0)
      .bytes("key", &key.0)
      .bool("discard", *discard),
    Request::ListCatalog {
      directory,
      catalog,
      info,
    } => map
      .text("op", "list-catalog")
      .bytes("directory", &directory.0)
      .bytes("catalog", &catalog.0)
      .opt("name", info.name.clone().map(Value::Text))
      .opt("description", info.description.clone().map(Value::Text)),
    Request::UnlistCatalog { directory, catalog } => map
      .text("op", "unlist-catalog")
      .bytes("directory", &directory.0)
      .bytes("catalog", &catalog.0),
    Request::Block {
      blocklist,
      content,
      reason,
      note,
    } => map
      .text("op", "block")
      .bytes("catalog", &blocklist.0)
      .bytes("content", &content.0)
      .text("reason", reason.name())
      .opt("note", note.clone().map(Value::Text)),
    Request::Unblock { blocklist, content } => map
      .text("op", "unblock")
      .bytes("catalog", &blocklist.0)
      .bytes("content", &content.0),
    Request::Review { catalog } => map.text("op", "review").bytes("catalog", &catalog.0),
    Request::Approve {
      catalog,
      version,
      files,
    } => map
      .text("op", "approve")
      .bytes("catalog", &catalog.0)
      .opt("version", version.map(|v| Value::Bytes(v.to_vec())))
      .value(
        "files",
        Value::Array(files.iter().map(|f| Value::Bytes(f.0.to_vec())).collect()),
      ),
    Request::RequestOwner {
      catalog,
      out,
      next_recovery,
    } => map
      .text("op", "request-owner")
      .bytes("catalog", &catalog.0)
      .opt(
        "out",
        out.as_deref().map(path_text).transpose()?.map(Value::from),
      )
      .value("next_recovery", new_recovery_value(next_recovery)?),
    Request::TransferOwner {
      catalog,
      request,
      key,
      recovery,
    } => map
      .text("op", "transfer-owner")
      .bytes("catalog", &catalog.0)
      .value("request", given_value(request)?)
      .bytes("key", &key.0)
      .value("recovery", given_value(recovery)?),
    Request::RecoverCatalog {
      catalog,
      recovery,
      next_recovery,
    } => map
      .text("op", "recover-catalog")
      .bytes("catalog", &catalog.0)
      .value("recovery", given_value(recovery)?)
      .value("next_recovery", new_recovery_value(next_recovery)?),
    Request::Publish {
      catalog,
      file,
      info,
    } => map
      .text("op", "publish")
      .bytes("catalog", &catalog.0)
      .text("file", path_text(file)?)
      .value("info", arrivals::encode_info(info)?),
    Request::PublishArrived {
      catalog,
      files,
      replace,
    } => map
      .text("op", "publish_arrived")
      .bytes("catalog", &catalog.0)
      .value(
        "files",
        arrivals::encode_files(files, arrivals::encode_info)?,
      )
      .bool("replace", *replace),
    Request::TakeIn {
      folder,
      files,
      settings,
    } => map
      .text("op", "take_in")
      .text("folder", path_text(folder)?)
      .value(
        "files",
        arrivals::encode_files(files, |name| Ok(Value::Text(name.clone())))?,
      )
      .opt("settings", settings.as_ref().map(folders::encode_settings)),
    Request::Read { content, out } => map
      .text("op", "read")
      .bytes("content", &content.0)
      .text("out", path_text(out)?),
    Request::Import { folder } => map.text("op", "import").text("folder", path_text(folder)?),
    Request::Reload { config } => map.text("op", "reload").text("config", path_text(config)?),
    Request::Status { catalog } => map.text("op", "status").bytes("catalog", &catalog.0),
    Request::Mount { folder } => map.text("op", "mount").text("folder", path_text(folder)?),
    Request::Unmount { folder } => map.text("op", "unmount").text("folder", path_text(folder)?),
    Request::Needs => map.text("op", "needs"),
    Request::Restart => map.text("op", "restart"),
    Request::Overview => map.text("op", "overview"),
    Request::Names => map.text("op", "names"),
    Request::Seeds => map.text("op", "seeds"),
    Request::NetworkMap => map.text("op", "network-map"),
    Request::FileTransfers { with } => map
      .text("op", "file-transfers")
      .opt("with", with.map(|peer| Value::Text(peer.to_string()))),
    Request::FileTransfer { content, flow } => map
      .text("op", "file-transfer")
      .bytes("content", &content.0)
      .text("flow", flow.name()),
    Request::FolderStatus => map.text("op", "folder_status"),
    Request::FolderInside { folder, name } => map
      .text("op", "folder_inside")
      .text("folder", path_text(folder)?)
      .text("name", name),
    Request::Declare {
      folder,
      names,
      settings,
      replace,
    } => map
      .text("op", "declare")
      .text("folder", path_text(folder)?)
      .value("names", folders::texts(names))
      .opt("settings", settings.as_ref().map(folders::encode_settings))
      .bool("replace", *replace),
    Request::ListFiles { root, path, skip } => map
      .text("op", "list_files")
      .text("root", path_text(root)?)
      .text("path", path)
      .uint("skip", *skip),
    Request::MeasureFiles { root, paths } => map
      .text("op", "measure_files")
      .text("root", path_text(root)?)
      .value("paths", folders::texts(paths)),
    Request::MakeFolder { root, path } => map
      .text("op", "make_folder")
      .text("root", path_text(root)?)
      .text("path", path),
    Request::RenameFile { root, path, name } => map
      .text("op", "rename_file")
      .text("root", path_text(root)?)
      .text("path", path)
      .text("name", name),
    Request::MoveFiles {
      root,
      paths,
      to,
      folder,
    } => map
      .text("op", "move_files")
      .text("root", path_text(root)?)
      .value("paths", folders::texts(paths))
      .text("to", path_text(to)?)
      .text("folder", folder),
    Request::DeleteFiles { root, paths } => map
      .text("op", "delete_files")
      .text("root", path_text(root)?)
      .value("paths", folders::texts(paths)),
    Request::PutFiles { root, files } => map
      .text("op", "put_files")
      .text("root", path_text(root)?)
      .value(
        "files",
        arrivals::encode_files(files, |name| Ok(Value::Text(name.clone())))?,
      ),
    Request::Reindex => map.text("op", "reindex"),
    Request::StoreList { catalog, after } => map
      .text("op", "store_list")
      .opt("catalog", catalog.map(|c| Value::Bytes(c.0.to_vec())))
      .opt(
        "after_catalog",
        after.map(|(c, _)| Value::Bytes(c.0.to_vec())),
      )
      .opt(
        "after_content",
        after.map(|(_, f)| Value::Bytes(f.0.to_vec())),
      ),
    Request::CatalogFolder {
      catalog,
      path,
      skip,
    } => map
      .text("op", "catalog_folder")
      .bytes("catalog", &catalog.0)
      .text("path", path)
      .uint("skip", *skip),
    Request::Unpublish {
      catalog,
      content,
      reason,
      note,
    } => map
      .text("op", "unpublish")
      .bytes("catalog", &catalog.0)
      .bytes("content", &content.0)
      .text("reason", reason.name())
      .opt("note", note.clone().map(Value::Text)),
  };
  canonical_bytes(map.build()).map_err(|e| invalid(e.0))
}

/// Decodes a request and checks its version and cookie.
pub(super) fn decode_request(bytes: &[u8], cookie: &blake3::Hash) -> Result<Request, NodeError> {
  let cbor = |e: kimquy_content::cbor::CborError| invalid(e.0);
  let mut fields = Fields::new(decode_canonical(bytes).map_err(cbor)?).map_err(cbor)?;
  let version = fields.uint("v").map_err(cbor)?;
  if version != VERSION {
    return Err(invalid(format!(
      "control protocol {version} is not supported; this node speaks {VERSION}"
    )));
  }
  // `blake3::Hash` compares in constant time.
  if blake3::hash(&fields.bytes("cookie").map_err(cbor)?) != *cookie {
    return Err(invalid("wrong control cookie"));
  }
  let op = fields.text("op").map_err(cbor)?;
  let request = match op.as_str() {
    "create-catalog" => Request::CreateCatalog {
      kind: CatalogKind::from_name(&fields.text("kind").map_err(cbor)?)?,
      name: fields.text("name").map_err(cbor)?,
      contact: fields.text("contact").map_err(cbor)?,
      defaults: PublisherParams::decode(fields.take("defaults").map_err(cbor)?)?,
      recovery: read_new_recovery(fields.take("recovery").map_err(cbor)?)?,
    },
    "edit-catalog" => Request::EditCatalog {
      catalog: CatalogId(fields.hash("catalog").map_err(cbor)?),
      edit: CatalogEdit {
        name: fields.text_opt("name").map_err(cbor)?,
        contact: fields.text_opt("contact").map_err(cbor)?,
        description: fields.text_opt("description").map_err(cbor)?,
        homepage: fields.text_opt("homepage").map_err(cbor)?,
        languages: fields
          .array_opt("languages")
          .map_err(cbor)?
          .map(|all| all.into_iter().map(|v| as_text(v, "language")).collect())
          .transpose()
          .map_err(cbor)?,
        defaults: PublisherParams::decode(fields.take("defaults").map_err(cbor)?)?,
      },
    },
    "signer-key" => Request::SignerKey {
      catalog: CatalogId(fields.hash("catalog").map_err(cbor)?),
    },
    "add-signer" => Request::AddSigner {
      catalog: CatalogId(fields.hash("catalog").map_err(cbor)?),
      key: KeyId(fields.hash("key").map_err(cbor)?),
      label: fields.text("label").map_err(cbor)?,
    },
    "revoke-signer" => Request::RevokeSigner {
      catalog: CatalogId(fields.hash("catalog").map_err(cbor)?),
      key: KeyId(fields.hash("key").map_err(cbor)?),
      discard: fields.bool_opt("discard").map_err(cbor)? == Some(true),
    },
    "list-catalog" => Request::ListCatalog {
      directory: CatalogId(fields.hash("directory").map_err(cbor)?),
      catalog: CatalogId(fields.hash("catalog").map_err(cbor)?),
      info: ListingInfo {
        name: fields.text_opt("name").map_err(cbor)?,
        description: fields.text_opt("description").map_err(cbor)?,
      },
    },
    "unlist-catalog" => Request::UnlistCatalog {
      directory: CatalogId(fields.hash("directory").map_err(cbor)?),
      catalog: CatalogId(fields.hash("catalog").map_err(cbor)?),
    },
    "block" => Request::Block {
      blocklist: CatalogId(fields.hash("catalog").map_err(cbor)?),
      content: ContentId(fields.hash("content").map_err(cbor)?),
      reason: RemovalReason::from_name(&fields.text("reason").map_err(cbor)?)?,
      note: fields.text_opt("note").map_err(cbor)?,
    },
    "unblock" => Request::Unblock {
      blocklist: CatalogId(fields.hash("catalog").map_err(cbor)?),
      content: ContentId(fields.hash("content").map_err(cbor)?),
    },
    "review" => Request::Review {
      catalog: CatalogId(fields.hash("catalog").map_err(cbor)?),
    },
    "approve" => Request::Approve {
      catalog: CatalogId(fields.hash("catalog").map_err(cbor)?),
      version: fields.hash_opt("version").map_err(cbor)?,
      files: fields
        .array("files")
        .map_err(cbor)?
        .into_iter()
        .map(|v| kimquy_content::cbor::as_hash(v, "a ContentID").map(ContentId))
        .collect::<Result<_, _>>()
        .map_err(cbor)?,
    },
    "request-owner" => Request::RequestOwner {
      catalog: CatalogId(fields.hash("catalog").map_err(cbor)?),
      out: fields
        .text_opt("out")
        .map_err(cbor)?
        .map(absolute)
        .transpose()?,
      next_recovery: read_new_recovery(fields.take("next_recovery").map_err(cbor)?)?,
    },
    "transfer-owner" => Request::TransferOwner {
      catalog: CatalogId(fields.hash("catalog").map_err(cbor)?),
      request: read_given(fields.take("request").map_err(cbor)?)?,
      key: KeyId(fields.hash("key").map_err(cbor)?),
      recovery: read_given(fields.take("recovery").map_err(cbor)?)?,
    },
    "recover-catalog" => Request::RecoverCatalog {
      catalog: CatalogId(fields.hash("catalog").map_err(cbor)?),
      recovery: read_given(fields.take("recovery").map_err(cbor)?)?,
      next_recovery: read_new_recovery(fields.take("next_recovery").map_err(cbor)?)?,
    },
    "publish" => Request::Publish {
      catalog: CatalogId(fields.hash("catalog").map_err(cbor)?),
      file: absolute(fields.text("file").map_err(cbor)?)?,
      info: arrivals::decode_info(fields.take("info").map_err(cbor)?)?,
    },
    "publish_arrived" => Request::PublishArrived {
      catalog: CatalogId(fields.hash("catalog").map_err(cbor)?),
      files: arrivals::decode_files(fields.array("files").map_err(cbor)?, arrivals::decode_info)?,
      replace: fields.bool_opt("replace").map_err(cbor)? == Some(true),
    },
    "take_in" => Request::TakeIn {
      folder: absolute(fields.text("folder").map_err(cbor)?)?,
      files: arrivals::decode_files(fields.array("files").map_err(cbor)?, |name| {
        as_text(name, "a file name").map_err(cbor)
      })?,
      settings: fields
        .take_opt("settings")
        .map(folders::decode_settings)
        .transpose()?,
    },
    "unpublish" => Request::Unpublish {
      catalog: CatalogId(fields.hash("catalog").map_err(cbor)?),
      content: ContentId(fields.hash("content").map_err(cbor)?),
      reason: RemovalReason::from_name(&fields.text("reason").map_err(cbor)?)?,
      note: fields.text_opt("note").map_err(cbor)?,
    },
    "read" => Request::Read {
      content: ContentId(fields.hash("content").map_err(cbor)?),
      out: absolute(fields.text("out").map_err(cbor)?)?,
    },
    "mount" => Request::Mount {
      folder: absolute(fields.text("folder").map_err(cbor)?)?,
    },
    "unmount" => Request::Unmount {
      folder: absolute(fields.text("folder").map_err(cbor)?)?,
    },
    "reload" => Request::Reload {
      config: absolute(fields.text("config").map_err(cbor)?)?,
    },
    "needs" => Request::Needs,
    "restart" => Request::Restart,
    "overview" => Request::Overview,
    "names" => Request::Names,
    "seeds" => Request::Seeds,
    "network-map" => Request::NetworkMap,
    "file-transfers" => Request::FileTransfers {
      with: fields
        .text_opt("with")
        .map_err(cbor)?
        .map(|peer| peer.parse())
        .transpose()?,
    },
    "file-transfer" => Request::FileTransfer {
      content: ContentId(fields.hash("content").map_err(cbor)?),
      flow: decode_flow(&fields.text("flow").map_err(cbor)?)?,
    },
    "folder_status" => Request::FolderStatus,
    "folder_inside" => Request::FolderInside {
      folder: absolute(fields.text("folder").map_err(cbor)?)?,
      name: fields.text("name").map_err(cbor)?,
    },
    "declare" => Request::Declare {
      folder: absolute(fields.text("folder").map_err(cbor)?)?,
      names: folders::read_texts(fields.array("names").map_err(cbor)?)?,
      settings: fields
        .take_opt("settings")
        .map(folders::decode_settings)
        .transpose()?,
      replace: fields.bool_opt("replace").map_err(cbor)? == Some(true),
    },
    "list_files" => Request::ListFiles {
      root: absolute(fields.text("root").map_err(cbor)?)?,
      path: fields.text("path").map_err(cbor)?,
      skip: fields.uint("skip").map_err(cbor)?,
    },
    "measure_files" => Request::MeasureFiles {
      root: absolute(fields.text("root").map_err(cbor)?)?,
      paths: folders::read_texts(fields.array("paths").map_err(cbor)?)?,
    },
    "make_folder" => Request::MakeFolder {
      root: absolute(fields.text("root").map_err(cbor)?)?,
      path: fields.text("path").map_err(cbor)?,
    },
    "rename_file" => Request::RenameFile {
      root: absolute(fields.text("root").map_err(cbor)?)?,
      path: fields.text("path").map_err(cbor)?,
      name: fields.text("name").map_err(cbor)?,
    },
    "move_files" => Request::MoveFiles {
      root: absolute(fields.text("root").map_err(cbor)?)?,
      paths: folders::read_texts(fields.array("paths").map_err(cbor)?)?,
      to: absolute(fields.text("to").map_err(cbor)?)?,
      folder: fields.text("folder").map_err(cbor)?,
    },
    "delete_files" => Request::DeleteFiles {
      root: absolute(fields.text("root").map_err(cbor)?)?,
      paths: folders::read_texts(fields.array("paths").map_err(cbor)?)?,
    },
    "put_files" => Request::PutFiles {
      root: absolute(fields.text("root").map_err(cbor)?)?,
      files: arrivals::decode_files(fields.array("files").map_err(cbor)?, |name| {
        as_text(name, "a path").map_err(cbor)
      })?,
    },
    "reindex" => Request::Reindex,
    "store_list" => Request::StoreList {
      catalog: fields.hash_opt("catalog").map_err(cbor)?.map(CatalogId),
      after: match (
        fields.hash_opt("after_catalog").map_err(cbor)?,
        fields.hash_opt("after_content").map_err(cbor)?,
      ) {
        (Some(catalog), Some(content)) => Some((CatalogId(catalog), ContentId(content))),
        (None, None) => None,
        _ => return Err(invalid("a listing cursor names a catalog and a file")),
      },
    },
    "catalog_folder" => Request::CatalogFolder {
      catalog: CatalogId(fields.hash("catalog").map_err(cbor)?),
      path: fields.text("path").map_err(cbor)?,
      skip: fields.uint("skip").map_err(cbor)?,
    },
    "status" => Request::Status {
      catalog: CatalogId(fields.hash("catalog").map_err(cbor)?),
    },
    "import" => Request::Import {
      folder: absolute(fields.text("folder").map_err(cbor)?)?,
    },
    other => return Err(invalid(format!("unknown control request {other}"))),
  };
  fields.finish().map_err(cbor)?;
  Ok(request)
}

pub(super) fn encode_reply(reply: &Result<Reply, String>) -> Result<Vec<u8>, NodeError> {
  let map = match reply {
    Ok(Reply::Catalog(catalog)) => MapBuilder::new().bytes("catalog", &catalog.0),
    Ok(Reply::Key(key)) => MapBuilder::new().bytes("key", &key.0),
    Ok(Reply::Requested(key, request)) => MapBuilder::new()
      .bytes("asking", &key.0)
      .bytes("request", request),
    Ok(Reply::Content(content)) => MapBuilder::new().bytes("content", &content.0),
    Ok(Reply::Removed) => MapBuilder::new().bool("removed", true),
    Ok(Reply::Mounted) => MapBuilder::new().bool("mounted", true),
    Ok(Reply::Restarting) => MapBuilder::new().bool("restarting", true),
    Ok(Reply::Reloaded(restart)) => MapBuilder::new().value(
      "reloaded",
      Value::Array(
        restart
          .iter()
          .map(|name| Value::Text(name.clone()))
          .collect(),
      ),
    ),
    Ok(Reply::Read(read)) => MapBuilder::new().value(
      "read",
      MapBuilder::new()
        .uint("from_store", read.from_store)
        .uint("from_holders", read.from_holders)
        .uint("from_sources", read.from_sources)
        .build(),
    ),
    Ok(Reply::Imported(imported)) => MapBuilder::new().value(
      "imported",
      MapBuilder::new()
        .uint("hashed", imported.hashed)
        .uint("imported", imported.imported)
        .uint("mismatched", imported.mismatched)
        .uint("unreadable", imported.unreadable)
        .build(),
    ),
    Ok(Reply::Status(status)) => MapBuilder::new().value("status", encode_status(status)),
    Ok(Reply::Overview(overview)) => MapBuilder::new().value("overview", encode_overview(overview)),
    Ok(Reply::FileTransfers(transfers)) => {
      MapBuilder::new().value("transfers", encode_transfers(transfers))
    }
    Ok(Reply::Names(names)) => MapBuilder::new().value("names", encode_names_of(names)),
    Ok(Reply::Seeds(seeds)) => MapBuilder::new().value("seeds", encode_seeds(seeds)),
    Ok(Reply::NetworkMap(map)) => MapBuilder::new().value("map", encode_map(map)),
    Ok(Reply::FileTransfer(details)) => MapBuilder::new()
      .bool("moving", details.is_some())
      .opt("transfer", details.as_ref().map(encode_details)),
    Ok(Reply::Needs(needs)) => MapBuilder::new().value(
      "needs",
      Value::Array(
        needs
          .iter()
          .map(|n| {
            MapBuilder::new()
              .bytes("catalog", &n.catalog.0)
              .text("name", &n.name)
              .uint("holders", u64::from(n.holders))
              .uint("established", u64::from(n.established))
              .uint("needed", u64::from(n.needed))
              .build()
          })
          .collect(),
      ),
    ),
    Ok(Reply::Approved(count)) => MapBuilder::new().uint("approved", *count),
    Ok(Reply::Waiting(waiting)) => MapBuilder::new().value(
      "waiting",
      MapBuilder::new()
        .bytes("catalog", &waiting.catalog.0)
        .bytes("version", &waiting.version)
        .uint("total", waiting.total)
        .value(
          "files",
          Value::Array(
            waiting
              .files
              .iter()
              .map(|f| {
                MapBuilder::new()
                  .bytes("content", &f.content.0)
                  .text("path", &f.path)
                  .text("title", &f.title)
                  .text("license", &f.license)
                  .uint("size", f.size)
                  .opt("replaces", f.replaces.clone().map(Value::Text))
                  .build()
              })
              .collect(),
          ),
        )
        .build(),
    ),
    Ok(Reply::Listing(listing)) => MapBuilder::new().value(
      "listing",
      MapBuilder::new()
        .bool("more", listing.more)
        .value("files", stored_files(&listing.files))
        .build(),
    ),
    Ok(Reply::CatalogFolder(folder)) => MapBuilder::new().value(
      "catalog_folder",
      MapBuilder::new()
        .bool("more", folder.more)
        .value(
          "folders",
          Value::Array(
            folder
              .folders
              .iter()
              .map(|f| {
                MapBuilder::new()
                  .text("name", &f.name)
                  .uint("files", f.files)
                  .uint("bytes", f.bytes)
                  .build()
              })
              .collect(),
          ),
        )
        .value("files", stored_files(&folder.files))
        .build(),
    ),
    Ok(Reply::Reindexed(report)) => MapBuilder::new().value(
      "reindexed",
      MapBuilder::new()
        .uint("layouts", report.layouts as u64)
        .uint("shards", report.shards as u64)
        .uint("missing_shards", report.missing_shards as u64)
        .uint("whole_files", report.whole_files as u64)
        .uint("removed", report.removed as u64)
        .uint("skipped_layouts", report.skipped_layouts as u64)
        .uint("unreadable", report.unreadable as u64)
        .value(
          "unowned",
          Value::Array(
            report
              .unowned
              .iter()
              .map(|c| Value::Bytes(c.0.to_vec()))
              .collect(),
          ),
        )
        .build(),
    ),
    Ok(Reply::Folders(folders)) => MapBuilder::new().value(
      "folders",
      Value::Array(folders.iter().map(folders::encode_folder).collect()),
    ),
    Ok(Reply::FolderInside(inside)) => {
      MapBuilder::new().value("inside", folders::encode_inside(inside))
    }
    Ok(Reply::Arrived(arrived)) => {
      MapBuilder::new().value("arrived", arrivals::encode_arrived(arrived))
    }
    Ok(Reply::FilesPage(page)) => {
      MapBuilder::new().value("files_page", folders::encode_files_page(page))
    }
    Ok(Reply::Measured(measured)) => {
      MapBuilder::new().value("measured", folders::encode_measured(measured))
    }
    Ok(Reply::Changed(files)) => {
      // An empty text stands for a file that was changed.
      let one = |one: &Result<(), String>| one.clone().err().unwrap_or_default();
      let files: Vec<String> = files.iter().map(one).collect();
      MapBuilder::new().value("changed", folders::texts(&files))
    }
    Ok(Reply::Declared(declared)) => {
      MapBuilder::new().value("declared", folders::encode_declared(declared))
    }
    Err(message) => MapBuilder::new().text("error", message),
  };
  canonical_bytes(map.build()).map_err(|e| invalid(e.0))
}

pub(super) fn decode_reply(bytes: &[u8]) -> Result<Reply, NodeError> {
  let cbor = |e: kimquy_content::cbor::CborError| invalid(e.0);
  let mut fields = Fields::new(decode_canonical(bytes).map_err(cbor)?).map_err(cbor)?;
  if let Some(message) = fields.text_opt("error").map_err(cbor)? {
    return Err(NodeError::Refused(message));
  }
  if let Some(catalog) = fields.hash_opt("catalog").map_err(cbor)? {
    return Ok(Reply::Catalog(CatalogId(catalog)));
  }
  if let Some(key) = fields.hash_opt("key").map_err(cbor)? {
    return Ok(Reply::Key(KeyId(key)));
  }
  if let Some(key) = fields.hash_opt("asking").map_err(cbor)? {
    let request = fields.bytes("request").map_err(cbor)?;
    return Ok(Reply::Requested(KeyId(key), request));
  }
  if let Some(content) = fields.hash_opt("content").map_err(cbor)? {
    return Ok(Reply::Content(ContentId(content)));
  }
  if fields.bool_opt("removed").map_err(cbor)? == Some(true) {
    return Ok(Reply::Removed);
  }
  if fields.bool_opt("mounted").map_err(cbor)? == Some(true) {
    return Ok(Reply::Mounted);
  }
  if fields.bool_opt("restarting").map_err(cbor)? == Some(true) {
    return Ok(Reply::Restarting);
  }
  if let Some(restart) = fields.array_opt("reloaded").map_err(cbor)? {
    let names = restart
      .into_iter()
      .map(|name| match name {
        Value::Text(name) => Ok(name),
        _ => Err(invalid("an option name is text")),
      })
      .collect::<Result<_, _>>()?;
    return Ok(Reply::Reloaded(names));
  }
  if let Some(read) = fields.take_opt("read") {
    let mut counts = Fields::new(read).map_err(cbor)?;
    return Ok(Reply::Read(ReadReport {
      from_store: counts.uint("from_store").map_err(cbor)?,
      from_holders: counts.uint("from_holders").map_err(cbor)?,
      from_sources: counts.uint("from_sources").map_err(cbor)?,
    }));
  }
  if let Some(inside) = fields.take_opt("inside") {
    return Ok(Reply::FolderInside(folders::decode_inside(inside)?));
  }
  if let Some(page) = fields.take_opt("files_page") {
    return Ok(Reply::FilesPage(folders::decode_files_page(page)?));
  }
  if let Some(measured) = fields.take_opt("measured") {
    return Ok(Reply::Measured(folders::decode_measured(measured)?));
  }
  if let Some(files) = fields.array_opt("changed").map_err(cbor)? {
    let one = |error: String| if error.is_empty() { Ok(()) } else { Err(error) };
    let files = folders::read_texts(files)?;
    return Ok(Reply::Changed(files.into_iter().map(one).collect()));
  }
  if let Some(arrived) = fields.array_opt("arrived").map_err(cbor)? {
    return Ok(Reply::Arrived(arrivals::decode_arrived(arrived)?));
  }
  if let Some(declared) = fields.take_opt("declared") {
    return Ok(Reply::Declared(folders::decode_declared(declared)?));
  }
  if let Some(transfers) = fields.array_opt("transfers").map_err(cbor)? {
    return Ok(Reply::FileTransfers(decode_transfers(transfers)?));
  }
  if let Some(names) = fields.take_opt("names") {
    return Ok(Reply::Names(decode_names_of(names)?));
  }
  if let Some(seeds) = fields.array_opt("seeds").map_err(cbor)? {
    return Ok(Reply::Seeds(decode_seeds(seeds)?));
  }
  if let Some(map) = fields.take_opt("map") {
    return Ok(Reply::NetworkMap(decode_map(map)?));
  }
  if fields.bool_opt("moving").map_err(cbor)?.is_some() {
    let details = fields.take_opt("transfer").map(decode_details);
    return Ok(Reply::FileTransfer(details.transpose()?));
  }
  if let Some(needs) = fields.array_opt("needs").map_err(cbor)? {
    let small = |n: u64| u32::try_from(n).map_err(|_| invalid("a count is too large"));
    let mut decoded = Vec::new();
    for need in needs {
      let mut n = Fields::new(need).map_err(cbor)?;
      decoded.push(Need {
        catalog: CatalogId(n.hash("catalog").map_err(cbor)?),
        name: n.text("name").map_err(cbor)?,
        holders: small(n.uint("holders").map_err(cbor)?)?,
        established: small(n.uint("established").map_err(cbor)?)?,
        needed: small(n.uint("needed").map_err(cbor)?)?,
      });
    }
    return Ok(Reply::Needs(decoded));
  }
  if let Some(overview) = fields.take_opt("overview") {
    return Ok(Reply::Overview(decode_overview(overview)?));
  }
  if let Some(status) = fields.take_opt("status") {
    return Ok(Reply::Status(decode_status(status)?));
  }
  if let Some(count) = fields.uint_opt("approved").map_err(cbor)? {
    return Ok(Reply::Approved(count));
  }
  if let Some(waiting) = fields.take_opt("waiting") {
    let mut w = Fields::new(waiting).map_err(cbor)?;
    let mut files = Vec::new();
    for file in w.array("files").map_err(cbor)? {
      let mut f = Fields::new(file).map_err(cbor)?;
      files.push(WaitingFile {
        content: ContentId(f.hash("content").map_err(cbor)?),
        path: f.text("path").map_err(cbor)?,
        title: f.text("title").map_err(cbor)?,
        license: f.text("license").map_err(cbor)?,
        size: f.uint("size").map_err(cbor)?,
        replaces: f.text_opt("replaces").map_err(cbor)?,
      });
    }
    return Ok(Reply::Waiting(Waiting {
      catalog: CatalogId(w.hash("catalog").map_err(cbor)?),
      version: w.hash("version").map_err(cbor)?,
      total: w.uint("total").map_err(cbor)?,
      files,
    }));
  }
  if let Some(listing) = fields.take_opt("listing") {
    let mut listing = Fields::new(listing).map_err(cbor)?;
    let more = listing.bool_opt("more").map_err(cbor)? == Some(true);
    let files = decode_stored_files(&mut listing).map_err(cbor)?;
    return Ok(Reply::Listing(Listing { files, more }));
  }
  if let Some(folder) = fields.take_opt("catalog_folder") {
    let mut folder = Fields::new(folder).map_err(cbor)?;
    let more = folder.bool_opt("more").map_err(cbor)? == Some(true);
    let mut folders = Vec::new();
    for inner in folder.array("folders").map_err(cbor)? {
      let mut f = Fields::new(inner).map_err(cbor)?;
      folders.push(Subfolder {
        name: f.text("name").map_err(cbor)?,
        files: f.uint("files").map_err(cbor)?,
        bytes: f.uint("bytes").map_err(cbor)?,
      });
    }
    let files = decode_stored_files(&mut folder).map_err(cbor)?;
    return Ok(Reply::CatalogFolder(CatalogFolder {
      folders,
      files,
      more,
    }));
  }
  if let Some(report) = fields.take_opt("reindexed") {
    let mut r = Fields::new(report).map_err(cbor)?;
    let count = |n: u64| usize::try_from(n).map_err(|_| invalid("a count is too large"));
    return Ok(Reply::Reindexed(ReindexReport {
      layouts: count(r.uint("layouts").map_err(cbor)?)?,
      shards: count(r.uint("shards").map_err(cbor)?)?,
      missing_shards: count(r.uint("missing_shards").map_err(cbor)?)?,
      whole_files: count(r.uint("whole_files").map_err(cbor)?)?,
      removed: count(r.uint("removed").map_err(cbor)?)?,
      skipped_layouts: count(r.uint("skipped_layouts").map_err(cbor)?)?,
      unreadable: count(r.uint("unreadable").map_err(cbor)?)?,
      unowned: r
        .array("unowned")
        .map_err(cbor)?
        .into_iter()
        .map(|v| kimquy_content::cbor::as_hash(v, "a ContentID").map(ContentId))
        .collect::<Result<_, _>>()
        .map_err(cbor)?,
    }));
  }
  if let Some(folders) = fields.array_opt("folders").map_err(cbor)? {
    return Ok(Reply::Folders(
      folders
        .into_iter()
        .map(folders::decode_folder)
        .collect::<Result<_, _>>()?,
    ));
  }
  if let Some(imported) = fields.take_opt("imported") {
    let mut counts = Fields::new(imported).map_err(cbor)?;
    return Ok(Reply::Imported(Imported {
      hashed: counts.uint("hashed").map_err(cbor)?,
      imported: counts.uint("imported").map_err(cbor)?,
      mismatched: counts.uint("mismatched").map_err(cbor)?,
      unreadable: counts.uint("unreadable").map_err(cbor)?,
    }));
  }
  Err(invalid("the node sent a reply this command does not know"))
}

fn text_opt(value: &Option<String>) -> Option<Value> {
  value.clone().map(Value::Text)
}

fn standing_name(standing: HolderStanding) -> &'static str {
  match standing {
    HolderStanding::Proven => "proven",
    HolderStanding::Unproven => "unproven",
    HolderStanding::Lost => "lost",
  }
}

fn encode_status(status: &CatalogStatus) -> Value {
  let holders = status
    .holders
    .iter()
    .map(|h| {
      MapBuilder::new()
        .bytes("public_key", &h.public_key)
        .uint("capacity", h.capacity)
        .opt("declared_country", text_opt(&h.declared.country))
        .opt("declared_network", text_opt(&h.declared.network))
        .opt("country", text_opt(&h.counted.country))
        .opt("network", text_opt(&h.counted.network))
        .text("standing", standing_name(h.standing))
        .bool("answered", h.answered)
        .opt("proven_since", h.proven_since.map(Value::from))
        .opt("trusted_since", h.trusted_since.map(Value::from))
        .opt("address", direct_of(h.route.as_ref()))
        .opt("relay", relay_of(h.route.as_ref()))
        .build()
    })
    .collect();
  let listed = status.listed.iter().map(encode_file_status).collect();
  MapBuilder::new()
    .value("holders", Value::Array(holders))
    .uint("files", status.files)
    .uint("shards_per_group", u64::from(status.shards_per_group))
    .uint("below_target", status.below_target)
    .value("spread", encode_spread(&status.spread))
    .value("listed", Value::Array(listed))
    .opt("weakest", status.weakest.as_ref().map(encode_file_status))
    .build()
}

pub(super) fn direct_of(route: Option<&Route>) -> Option<Value> {
  match route {
    Some(Route::Direct(address)) => Some(Value::Text(address.to_string())),
    _ => None,
  }
}

pub(super) fn relay_of(route: Option<&Route>) -> Option<Value> {
  match route {
    Some(Route::Relay(url)) => Some(Value::Text(url.clone())),
    _ => None,
  }
}

/// The route in the fields `address` and `relay`.
pub(super) fn decode_route(fields: &mut Fields) -> Result<Option<Route>, NodeError> {
  let cbor = |e: kimquy_content::cbor::CborError| invalid(e.0);
  let relay = fields.text_opt("relay").map_err(cbor)?;
  Ok(match fields.text_opt("address").map_err(cbor)? {
    Some(address) => {
      Some(Route::Direct(address.parse().map_err(|_| {
        invalid(format!("{address} is not an IP address"))
      })?))
    }
    None => relay.map(Route::Relay),
  })
}

/// The kinds of files in a spread, by the name of their field.
fn spread_fields(spread: &mut Spread) -> [(&'static str, &mut Files); 5] {
  [
    ("enough", &mut spread.enough),
    ("below", &mut spread.below),
    ("critical", &mut spread.critical),
    ("lost", &mut spread.lost),
    ("unknown", &mut spread.unknown),
  ]
}

fn encode_spread(spread: &Spread) -> Value {
  let mut spread = *spread;
  let mut map = MapBuilder::new();
  for (name, files) in spread_fields(&mut spread) {
    let pair = vec![Value::from(files.count), Value::from(files.bytes)];
    map = map.value(name, Value::Array(pair));
  }
  map.build()
}

fn decode_spread(value: Value) -> Result<Spread, NodeError> {
  let cbor = |e: kimquy_content::cbor::CborError| invalid(e.0);
  let mut fields = Fields::new(value).map_err(cbor)?;
  let mut spread = Spread::default();
  for (name, files) in spread_fields(&mut spread) {
    let number = |value: &Value| value.as_integer().and_then(|n| u64::try_from(n).ok());
    let pair = fields.array(name).map_err(cbor)?;
    let [Some(count), Some(bytes)] = [0, 1].map(|at| pair.get(at).and_then(number)) else {
      return Err(invalid(format!("{name} is not a count and a size")));
    };
    *files = Files { count, bytes };
  }
  Ok(spread)
}

fn encode_file_status(file: &FileStatus) -> Value {
  MapBuilder::new()
    .bytes("content", &file.content.0)
    .text("path", &file.path)
    .uint("below_target", u64::from(file.below_target))
    .uint("fewest_live", u64::from(file.fewest_live))
    .uint("target", u64::from(file.target))
    .uint("data", u64::from(file.data))
    .build()
}

fn small(n: u64) -> Result<u32, NodeError> {
  u32::try_from(n).map_err(|_| invalid("a count in the status is too large"))
}

fn decode_file_status(value: Value) -> Result<FileStatus, NodeError> {
  let cbor = |e: kimquy_content::cbor::CborError| invalid(e.0);
  let mut f = Fields::new(value).map_err(cbor)?;
  Ok(FileStatus {
    content: ContentId(f.hash("content").map_err(cbor)?),
    path: f.text("path").map_err(cbor)?,
    below_target: small(f.uint("below_target").map_err(cbor)?)?,
    fewest_live: small(f.uint("fewest_live").map_err(cbor)?)?,
    target: small(f.uint("target").map_err(cbor)?)?,
    data: small(f.uint("data").map_err(cbor)?)?,
  })
}

fn encode_overview(overview: &Overview) -> Value {
  let catalogs = overview.catalogs.iter().map(|c| {
    let kind = c.kind.map(|kind| Value::Text(kind.name().into()));
    MapBuilder::new()
      .bytes("catalog", &c.catalog.0)
      .text("name", &c.name)
      .opt("kind", kind)
      .uint("entries", c.entries)
      .uint("quota", c.quota)
      .uint("used", c.used)
      .uint("files_held", c.files_held)
      .uint("waiting", c.waiting)
      .bool("published", c.published)
      .bool("followed", c.followed)
      .build()
  });
  let activity = overview.activity.iter().map(|a| {
    let (event, count, text) = match &a.event {
      Event::Fetched(n) => ("fetched", Some(*n), None),
      Event::Rebuilt(n) => ("rebuilt", Some(*n), None),
      Event::Released(n) => ("released", Some(*n), None),
      Event::Published(n) => ("published", Some(*n), None),
      Event::HoldersLost(n) => ("holders_lost", Some(*n), None),
      Event::Trouble(reason) => ("trouble", None, Some(reason.clone())),
      Event::Recovered => ("recovered", None, None),
    };
    MapBuilder::new()
      .uint("time", a.time)
      .opt("catalog", a.catalog.map(|c| Value::Bytes(c.0.to_vec())))
      .text("event", event)
      .opt("count", count.map(Value::from))
      .opt("text", text.map(Value::Text))
      .build()
  });
  let weak = overview.weak.iter().map(|alert| {
    MapBuilder::new()
      .bytes("catalog", &alert.catalog.0)
      .uint("holders", alert.holders.into())
      .uint("needed", alert.needed.into())
      .uint("below_target", alert.below_target)
      .uint("needs_source", alert.needs_source)
      .build()
  });
  MapBuilder::new()
    .bytes("public_key", &overview.public_key)
    .opt("invite", text_opt(&overview.invite))
    .uint("contacts", overview.contacts)
    .value(
      "contact_countries",
      Value::Array(
        overview
          .contact_countries
          .iter()
          .map(|(country, count)| {
            MapBuilder::new()
              .text("country", country)
              .uint("count", *count)
              .build()
          })
          .collect(),
      ),
    )
    .uint("proven", overview.proven)
    .value("catalogs", Value::Array(catalogs.collect()))
    .value("activity", Value::Array(activity.collect()))
    .value("weak", Value::Array(weak.collect()))
    .opt("newer_release", text_opt(&overview.newer_release))
    .build()
}

fn decode_overview(value: Value) -> Result<Overview, NodeError> {
  let cbor = |e: kimquy_content::cbor::CborError| invalid(e.0);
  let mut fields = Fields::new(value).map_err(cbor)?;
  let mut catalogs = Vec::new();
  for catalog in fields.array("catalogs").map_err(cbor)? {
    let mut c = Fields::new(catalog).map_err(cbor)?;
    let kind = c.text_opt("kind").map_err(cbor)?;
    catalogs.push(CatalogOverview {
      catalog: CatalogId(c.hash("catalog").map_err(cbor)?),
      name: c.text("name").map_err(cbor)?,
      kind: kind.as_deref().map(CatalogKind::from_name).transpose()?,
      entries: c.uint("entries").map_err(cbor)?,
      quota: c.uint("quota").map_err(cbor)?,
      used: c.uint("used").map_err(cbor)?,
      files_held: c.uint("files_held").map_err(cbor)?,
      waiting: c.uint("waiting").map_err(cbor)?,
      published: c.bool_opt("published").map_err(cbor)? == Some(true),
      followed: c.bool_opt("followed").map_err(cbor)? == Some(true),
    });
  }
  let mut contact_countries = BTreeMap::new();
  for entry in fields
    .array_opt("contact_countries")
    .map_err(cbor)?
    .unwrap_or_default()
  {
    let mut c = Fields::new(entry).map_err(cbor)?;
    contact_countries.insert(
      c.text("country").map_err(cbor)?,
      c.uint("count").map_err(cbor)?,
    );
  }
  let mut activity = Vec::new();
  for entry in fields.array("activity").map_err(cbor)? {
    let mut a = Fields::new(entry).map_err(cbor)?;
    let name = a.text("event").map_err(cbor)?;
    let count = a.uint_opt("count").map_err(cbor)?.unwrap_or_default();
    let event = match name.as_str() {
      "fetched" => Event::Fetched(count),
      "rebuilt" => Event::Rebuilt(count),
      "released" => Event::Released(count),
      "published" => Event::Published(count),
      "holders_lost" => Event::HoldersLost(count),
      "trouble" => Event::Trouble(a.text("text").map_err(cbor)?),
      "recovered" => Event::Recovered,
      other => return Err(invalid(format!("unknown event {other}"))),
    };
    activity.push(Activity {
      time: a.uint("time").map_err(cbor)?,
      catalog: a.hash_opt("catalog").map_err(cbor)?.map(CatalogId),
      event,
    });
  }
  let mut weak = Vec::new();
  // A node of an earlier release tells nothing of these.
  for alert in fields.array_opt("weak").map_err(cbor)?.unwrap_or_default() {
    let mut a = Fields::new(alert).map_err(cbor)?;
    weak.push(Alert {
      catalog: CatalogId(a.hash("catalog").map_err(cbor)?),
      holders: a.uint("holders").map_err(cbor)? as u32,
      needed: a.uint("needed").map_err(cbor)? as u32,
      below_target: a.uint("below_target").map_err(cbor)?,
      needs_source: a.uint("needs_source").map_err(cbor)?,
    });
  }
  Ok(Overview {
    weak,
    newer_release: fields.text_opt("newer_release").map_err(cbor)?,
    public_key: fields.hash("public_key").map_err(cbor)?,
    invite: fields.text_opt("invite").map_err(cbor)?,
    contacts: fields.uint("contacts").map_err(cbor)?,
    contact_countries,
    proven: fields.uint("proven").map_err(cbor)?,
    catalogs,
    activity,
  })
}

fn decode_status(value: Value) -> Result<CatalogStatus, NodeError> {
  let cbor = |e: kimquy_content::cbor::CborError| invalid(e.0);
  let mut fields = Fields::new(value).map_err(cbor)?;
  let mut holders = Vec::new();
  for holder in fields.array("holders").map_err(cbor)? {
    let mut h = Fields::new(holder).map_err(cbor)?;
    holders.push(HolderStatus {
      public_key: h.hash("public_key").map_err(cbor)?,
      capacity: h.uint("capacity").map_err(cbor)?,
      declared: Location {
        country: h.text_opt("declared_country").map_err(cbor)?,
        network: h.text_opt("declared_network").map_err(cbor)?,
      },
      counted: Location {
        country: h.text_opt("country").map_err(cbor)?,
        network: h.text_opt("network").map_err(cbor)?,
      },
      standing: match h.text("standing").map_err(cbor)?.as_str() {
        "proven" => HolderStanding::Proven,
        "unproven" => HolderStanding::Unproven,
        "lost" => HolderStanding::Lost,
        other => return Err(invalid(format!("unknown standing {other}"))),
      },
      answered: h.bool_opt("answered").map_err(cbor)? == Some(true),
      proven_since: h.uint_opt("proven_since").map_err(cbor)?,
      trusted_since: h.uint_opt("trusted_since").map_err(cbor)?,
      route: decode_route(&mut h)?,
    });
  }
  let mut listed = Vec::new();
  for file in fields.array("listed").map_err(cbor)? {
    listed.push(decode_file_status(file)?);
  }
  Ok(CatalogStatus {
    holders,
    files: fields.uint("files").map_err(cbor)?,
    shards_per_group: small(fields.uint("shards_per_group").map_err(cbor)?)?,
    below_target: fields.uint("below_target").map_err(cbor)?,
    spread: decode_spread(fields.take("spread").map_err(cbor)?)?,
    listed,
    weakest: fields
      .take_opt("weakest")
      .map(decode_file_status)
      .transpose()?,
  })
}

pub(super) fn frame_length(bytes: [u8; 4]) -> io::Result<usize> {
  let length = u32::from_be_bytes(bytes);
  if length > MAX_FRAME {
    return Err(io::Error::new(
      io::ErrorKind::InvalidData,
      "control frame too large",
    ));
  }
  Ok(length as usize)
}

pub(super) fn frame(bytes: &[u8]) -> io::Result<Vec<u8>> {
  let length = u32::try_from(bytes.len())
    .ok()
    .filter(|&n| n <= MAX_FRAME)
    .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "control frame too large"))?;
  let mut framed = length.to_be_bytes().to_vec();
  framed.extend_from_slice(bytes);
  Ok(framed)
}

fn stored_files(files: &[StoredFile]) -> Value {
  Value::Array(
    files
      .iter()
      .map(|f| {
        MapBuilder::new()
          .bytes("catalog", &f.catalog.0)
          .bytes("content", &f.content.0)
          .text("path", &f.path)
          .text("license", &f.license)
          .uint("size", f.size)
          .bool("whole", f.whole)
          .uint("shards", f.shards)
          .build()
      })
      .collect(),
  )
}

fn decode_stored_files(fields: &mut Fields) -> Result<Vec<StoredFile>, CborError> {
  let mut files = Vec::new();
  for file in fields.array("files")? {
    let mut f = Fields::new(file)?;
    files.push(StoredFile {
      catalog: CatalogId(f.hash("catalog")?),
      content: ContentId(f.hash("content")?),
      path: f.text("path")?,
      license: f.text("license")?,
      size: f.uint("size")?,
      whole: f.bool_opt("whole")? == Some(true),
      shards: f.uint("shards")?,
    });
  }
  Ok(files)
}
