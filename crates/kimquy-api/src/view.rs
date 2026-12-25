//! The node's answers as the interface reads them in JSON.

use kimquy_node::locate::Place;
use kimquy_node::{
  Applies, CatalogDetails, CatalogFolder, CatalogKeys, CatalogStatus, Declared, Event, FileStatus,
  FileTransfer, Files, FolderInside, FolderReport, HolderStanding, Names, Need, NetworkMap,
  NodeNames, Origin, Overview, Route, SeedStatus, SettledBy, StoredFile, TransferDetails, Value,
  Waiting, option_info,
};
use kimquy_search::{Hit, HitKind};
use serde_json::{Value as Json, json};

pub(crate) fn hex(bytes: &[u8]) -> String {
  bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn details(details: &CatalogDetails) -> Json {
  let header = &details.header;
  let signers = details.signers.iter().map(|signer| {
    json!({
      "key": signer.key.to_string(),
      "label": signer.label,
      "owner": signer.owner,
      "thisNode": details.own_key == Some(signer.key),
      "published": signer.version.is_some(),
    })
  });
  json!({
    "name": header.name,
    "contact": header.contact,
    "description": header.description,
    "homepage": header.homepage,
    "languages": header.languages,
    "signers": signers.collect::<Vec<_>>(),
    "owned": details.owned,
  })
}

pub(crate) fn overview(overview: &Overview) -> Json {
  let catalogs = overview.catalogs.iter().map(|c| {
    json!({
      "id": c.catalog.to_string(),
      "name": c.name,
      "kind": c.kind.map(|kind| kind.name()),
      "entries": c.entries,
      "quota": c.quota,
      "used": c.used,
      "filesHeld": c.files_held,
      "waiting": c.waiting,
      "published": c.published,
      "followed": c.followed,
    })
  });
  let activity = overview.activity.iter().map(|a| {
    let (event, count, text) = match &a.event {
      Event::Fetched(n) => ("fetched", Some(n), None),
      Event::Rebuilt(n) => ("rebuilt", Some(n), None),
      Event::Released(n) => ("released", Some(n), None),
      Event::Published(n) => ("published", Some(n), None),
      Event::HoldersLost(n) => ("holdersLost", Some(n), None),
      Event::Trouble(reason) => ("trouble", None, Some(reason)),
      Event::Recovered => ("recovered", None, None),
    };
    json!({
      "time": a.time,
      "catalog": a.catalog.map(|c| c.to_string()),
      "event": event,
      "count": count,
      "text": text,
    })
  });
  json!({
    "publicKey": hex(&overview.public_key),
    "invite": overview.invite,
    "contacts": overview.contacts,
    "contactCountries": overview.contact_countries,
    "proven": overview.proven,
    "catalogs": catalogs.collect::<Vec<_>>(),
    "activity": activity.collect::<Vec<_>>(),
    "weak": overview.weak.iter().map(|weak| json!({
      "catalog": weak.catalog.to_string(),
      "holders": weak.holders,
      "needed": weak.needed,
      "belowTarget": weak.below_target,
      "needsSource": weak.needs_source,
    })).collect::<Vec<_>>(),
    "newerRelease": overview.newer_release,
  })
}

/// How a connection reaches a peer: its IP address, or the relay between.
fn route(route: &Route) -> Json {
  match route {
    Route::Direct(address) => json!({ "address": address.to_string(), "relay": null }),
    Route::Relay(url) => json!({ "address": null, "relay": url }),
  }
}

pub(crate) fn names(names: &NodeNames) -> Json {
  let by_key: serde_json::Map<String, Json> = names
    .names
    .iter()
    .map(|(key, name)| (hex(key), json!(name)))
    .collect();
  json!({ "names": by_key, "more": names.more })
}

pub(crate) fn seed(seed: &SeedStatus) -> Json {
  let nodes = seed.nodes.iter().map(|node| {
    json!({
      "publicKey": hex(&node.public_key),
      "route": node.route.as_ref().map(route),
      "country": node.country,
      "answered": node.answered,
    })
  });
  json!({
    "seed": seed.seed,
    "builtIn": seed.built_in,
    "nodes": nodes.collect::<Vec<_>>(),
  })
}

/// About where an address is, in degrees.
fn place(place: &Place) -> Json {
  json!({
    "city": place.city,
    "latitude": f64::from(place.latitude) / 1000.0,
    "longitude": f64::from(place.longitude) / 1000.0,
  })
}

pub(crate) fn network_map(map: &NetworkMap) -> Json {
  let nodes = map.nodes.iter().map(|node| {
    json!({
      "id": node.id.to_string(),
      "route": node.route.as_ref().map(route),
      "country": node.country,
      "place": node.place.as_ref().map(place),
      "contact": node.contact,
      "files": node.files,
      "down": node.down,
      "up": node.up,
    })
  });
  let relays = map.relays.iter().map(|relay| {
    json!({
      "url": relay.url,
      "country": relay.country,
      "place": relay.place.as_ref().map(place),
    })
  });
  json!({
    "country": map.country,
    "place": map.place.as_ref().map(place),
    "cities": map.cities,
    "nodes": nodes.collect::<Vec<_>>(),
    "relays": relays.collect::<Vec<_>>(),
  })
}

pub(crate) fn transfer(transfer: &FileTransfer) -> Json {
  let listed = transfer.listed.as_ref();
  json!({
    "content": transfer.content.to_string(),
    "flow": transfer.flow.name(),
    "healing": transfer.healing,
    "catalog": listed.map(|(catalog, ..)| catalog.to_string()),
    "path": listed.map(|(_, path, _)| path),
    "size": listed.map(|(.., size)| size),
    "groups": transfer.groups.map(|(done, all)| json!({ "done": done, "all": all })),
    "received": transfer.received,
    "sent": transfer.sent,
    "down": transfer.down,
    "up": transfer.up,
    "left": transfer.left,
    "peers": transfer.peers,
    "sources": transfer.sources,
  })
}

pub(crate) fn transfer_details(details: &TransferDetails) -> Json {
  let peers = details.peers.iter().map(|peer| {
    json!({
      "publicKey": peer.public_key.map(|key| hex(&key)),
      "route": peer.route.as_ref().map(route),
      "country": peer.country,
      "client": peer.client,
      "received": peer.received,
      "sent": peer.sent,
      "down": peer.down,
      "up": peer.up,
    })
  });
  json!({
    "transfer": transfer(&details.transfer),
    "peers": peers.collect::<Vec<_>>(),
    "cells": details.cells,
  })
}

pub(crate) fn files(files: &Files) -> Json {
  json!({ "count": files.count, "bytes": files.bytes })
}

fn file_status(file: &FileStatus) -> Json {
  json!({
    "content": file.content.to_string(),
    "path": file.path,
    "live": file.fewest_live,
    "target": file.target,
    "needed": file.data,
  })
}

pub(crate) fn status(status: &CatalogStatus) -> Json {
  let holders = status.holders.iter().enumerate().map(|(index, h)| {
    json!({
      "publicKey": hex(&h.public_key),
      "thisNode": index == 0,
      "space": h.capacity,
      "country": h.counted.country,
      "network": h.counted.network,
      "standing": match h.standing {
        HolderStanding::Proven => "proven",
        HolderStanding::Unproven => "unproven",
        HolderStanding::Lost => "lost",
      },
      "answered": h.answered,
      "provenSince": h.proven_since,
      "declaredCountry": h.declared.country,
      "route": h.route.as_ref().map(route),
    })
  });
  json!({
    "holders": holders.collect::<Vec<_>>(),
    "files": status.files,
    "checked": status.checked(),
    "piecesPerGroup": status.shards_per_group,
    "belowTarget": status.below_target,
    "needsSource": status.needs_source(),
    "spread": {
      "enough": files(&status.spread.enough),
      "below": files(&status.spread.below),
      "critical": files(&status.spread.critical),
      "lost": files(&status.spread.lost),
      "unknown": files(&status.spread.unknown),
    },
    "weakest": status.weakest.as_ref().map(file_status),
    "listed": status.listed.iter().map(file_status).collect::<Vec<_>>(),
  })
}

pub(crate) fn waiting(waiting: &Waiting) -> Json {
  let files = waiting.files.iter().map(|file| {
    json!({
      "content": file.content.to_string(),
      "path": file.path,
      "title": file.title,
      "replaces": file.replaces,
      "license": file.license,
      "size": file.size,
    })
  });
  json!({
    "version": hex(&waiting.version),
    "total": waiting.total,
    "files": files.collect::<Vec<_>>(),
  })
}

pub(crate) fn file(file: &StoredFile) -> Json {
  json!({
    "content": file.content.to_string(),
    "path": file.path,
    "license": file.license,
    "size": file.size,
    "held": if file.whole { "whole" } else if file.shards > 0 { "pieces" } else { "no" },
    "pieces": file.shards,
  })
}

pub(crate) fn catalog_folder(folder: &CatalogFolder, skip: u64) -> Json {
  let folders = folder
    .folders
    .iter()
    .map(|inner| json!({ "name": inner.name, "files": inner.files, "bytes": inner.bytes }));
  let shown = (folder.folders.len() + folder.files.len()) as u64;
  json!({
    "folders": folders.collect::<Vec<_>>(),
    "files": folder.files.iter().map(file).collect::<Vec<_>>(),
    "next": folder.more.then(|| skip.saturating_add(shown)),
  })
}

pub(crate) fn need(need: &Need) -> Json {
  json!({
    "id": need.catalog.to_string(),
    "name": need.name,
    "holders": need.holders,
    "established": need.established,
    "needed": need.needed,
  })
}

pub(crate) fn hit(hit: &Hit) -> Json {
  match &hit.kind {
    HitKind::File {
      content_id,
      path,
      media_type,
      size,
    } => json!({
      "kind": "file",
      "catalog": hit.catalog,
      "content": content_id,
      "title": hit.title,
      "path": path,
      "license": hit.license,
      "mediaType": media_type,
      "size": size,
    }),
    HitKind::Catalog { catalog_id } => json!({
      "kind": "catalog",
      "catalog": hit.catalog,
      "id": catalog_id,
      "title": hit.title,
    }),
  }
}

fn value(value: &Value) -> Json {
  match value {
    Value::Text(text) => json!(text),
    Value::List(items) => json!(items),
    Value::Number(number) => json!(number),
    Value::Flag(on) => json!(on),
    Value::None => Json::Null,
  }
}

/// An option with its value, where the value comes from, and what the
/// interface needs to edit it: its kind, choices, description and default.
pub(crate) fn option(
  name: &str,
  current: &Value,
  origin: Origin,
  default: Option<&Value>,
  blocked: Option<&str>,
) -> Json {
  let info = option_info(name);
  let origin = match origin {
    Origin::Default => "default",
    Origin::Global => "node",
    Origin::Catalog => "catalog",
    Origin::File => "file",
  };
  json!({
    "name": name,
    "value": value(current),
    "origin": origin,
    "kind": info.as_ref().map(|i| i.kind),
    "choices": info.as_ref().map_or(&[][..], |i| i.choices),
    "about": info.as_ref().and_then(|i| i.about),
    "live": info.as_ref().is_none_or(|i| i.applies == Applies::Live),
    "onMachine": info.as_ref().is_some_and(|i| i.on_machine),
    "default": default.map_or(Json::Null, value),
    "blocked": blocked,
  })
}

pub(crate) fn folder(report: &FolderReport) -> Json {
  let names = |names: &Names| json!({ "total": names.total, "first": names.first });
  json!({
    "path": report.path.to_string_lossy(),
    "catalog": report.catalog.to_string(),
    "into": report.into,
    "error": report.error,
    "published": report.unchanged + report.published.total,
    "waiting": names(&report.waiting),
    "pending": names(&report.pending),
    "left": names(&report.left),
    "skipped": names(&report.skipped),
  })
}

pub(crate) fn declared(declared: &Declared) -> Json {
  json!({
    "files": declared.files,
    "folders": declared.folders,
    "sidecars": { "total": declared.sidecars.total, "first": declared.sidecars.first },
  })
}

pub(crate) fn folder_inside(inside: &FolderInside) -> Json {
  let folders = inside.folders.iter().map(|folder| {
    json!({
      "name": folder.name,
      "license": folder.license,
      "files": folder.files,
      "pending": folder.pending,
      "own": folder.own,
    })
  });
  let files = inside.files.iter().map(|file| {
    let (by, folder) = match &file.by {
      SettledBy::Sidecar => ("sidecar", None),
      SettledBy::File => ("file", None),
      SettledBy::Folder(folder) => ("folder", Some(folder)),
      SettledBy::PublishFolder => ("publishFolder", None),
    };
    json!({ "name": file.name, "license": file.license, "by": by, "folder": folder })
  });
  json!({
    "license": inside.license,
    "folders": folders.collect::<Json>(),
    "files": files.collect::<Json>(),
    "own": inside.own,
    "more": inside.more,
  })
}

/// The key this node holds for a catalog.
pub(crate) fn catalog_keys(keys: &CatalogKeys) -> Json {
  let recovery = keys.recovery.as_ref().map(|recovery| {
    json!({
      "key": recovery.id.to_string(),
      "file": recovery.written.as_ref().filter(|_| recovery.present).map(|file| file.to_string_lossy()),
      "checked": recovery.checked,
    })
  });
  json!({
    "id": keys.catalog.to_string(),
    "name": keys.name,
    "role": keys.role.name(),
    "key": keys.key.to_string(),
    "folder": keys.folder.to_string_lossy(),
    "recovery": recovery,
  })
}
