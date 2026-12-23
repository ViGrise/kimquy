//! Transfers, the network map, seeds and names on the control channel.

use ciborium::Value;
use kimquy_catalog::CatalogId;
use kimquy_content::ContentId;
use kimquy_content::cbor::{CborError, Fields, MapBuilder, as_bytes, as_text};

use super::codec::{decode_route, direct_of, invalid, relay_of};
use crate::locate::Place;
use crate::{
  FileTransfer, Flow, MapNode, MapRelay, NetworkMap, NodeError, NodeNames, SeedNode, SeedStatus,
  TransferDetails, TransferPeer,
};

fn cbor(e: CborError) -> NodeError {
  invalid(e.0)
}

pub(super) fn decode_flow(name: &str) -> Result<Flow, NodeError> {
  Flow::from_name(name).ok_or_else(|| invalid(format!("unknown flow {name}")))
}

fn encode_transfer(transfer: &FileTransfer) -> Value {
  let sources = transfer.sources.iter().cloned().map(Value::Text);
  let map = MapBuilder::new()
    .bytes("content", &transfer.content.0)
    .text("flow", transfer.flow.name())
    .bool("healing", transfer.healing)
    .uint("received", transfer.received)
    .uint("sent", transfer.sent)
    .uint("down", transfer.down)
    .uint("up", transfer.up)
    .uint("peers", transfer.peers)
    .value("sources", Value::Array(sources.collect()))
    .opt("left", transfer.left.map(Value::from))
    .opt("groups_done", transfer.groups.map(|(done, _)| done.into()))
    .opt("groups", transfer.groups.map(|(_, all)| all.into()));
  match &transfer.listed {
    Some((catalog, path, size)) => map
      .bytes("catalog", &catalog.0)
      .text("path", path)
      .uint("size", *size),
    None => map,
  }
  .build()
}

pub(super) fn encode_transfers(transfers: &[FileTransfer]) -> Value {
  Value::Array(transfers.iter().map(encode_transfer).collect())
}

fn decode_transfer(value: Value) -> Result<FileTransfer, NodeError> {
  let mut t = Fields::new(value).map_err(cbor)?;
  let listed = match t.hash_opt("catalog").map_err(cbor)? {
    Some(catalog) => Some((
      CatalogId(catalog),
      t.text("path").map_err(cbor)?,
      t.uint("size").map_err(cbor)?,
    )),
    None => None,
  };
  let done = t.uint_opt("groups_done").map_err(cbor)?;
  let sources = t.array("sources").map_err(cbor)?;
  Ok(FileTransfer {
    content: ContentId(t.hash("content").map_err(cbor)?),
    flow: decode_flow(&t.text("flow").map_err(cbor)?)?,
    listed,
    healing: t.bool_opt("healing").map_err(cbor)? == Some(true),
    groups: done.zip(t.uint_opt("groups").map_err(cbor)?),
    received: t.uint("received").map_err(cbor)?,
    sent: t.uint("sent").map_err(cbor)?,
    down: t.uint("down").map_err(cbor)?,
    up: t.uint("up").map_err(cbor)?,
    left: t.uint_opt("left").map_err(cbor)?,
    peers: t.uint("peers").map_err(cbor)?,
    sources: sources
      .into_iter()
      .map(|name| as_text(name, "a source").map_err(cbor))
      .collect::<Result<_, _>>()?,
  })
}

pub(super) fn decode_transfers(values: Vec<Value>) -> Result<Vec<FileTransfer>, NodeError> {
  values.into_iter().map(decode_transfer).collect()
}

pub(super) fn encode_details(details: &TransferDetails) -> Value {
  let peers = details.peers.iter().map(|peer| {
    let text = |text: &Option<String>| text.clone().map(Value::Text);
    MapBuilder::new()
      .opt(
        "public_key",
        peer.public_key.map(|key| Value::Bytes(key.to_vec())),
      )
      .opt("address", direct_of(peer.route.as_ref()))
      .opt("relay", relay_of(peer.route.as_ref()))
      .opt("country", text(&peer.country))
      .opt("client", text(&peer.client))
      .uint("received", peer.received)
      .uint("sent", peer.sent)
      .uint("down", peer.down)
      .uint("up", peer.up)
      .build()
  });
  MapBuilder::new()
    .value("transfer", encode_transfer(&details.transfer))
    .value("peers", Value::Array(peers.collect()))
    .bytes("cells", &details.cells)
    .build()
}

pub(super) fn decode_details(value: Value) -> Result<TransferDetails, NodeError> {
  let mut fields = Fields::new(value).map_err(cbor)?;
  let mut peers = Vec::new();
  for peer in fields.array("peers").map_err(cbor)? {
    let mut p = Fields::new(peer).map_err(cbor)?;
    peers.push(TransferPeer {
      public_key: p.hash_opt("public_key").map_err(cbor)?,
      route: decode_route(&mut p)?,
      country: p.text_opt("country").map_err(cbor)?,
      client: p.text_opt("client").map_err(cbor)?,
      received: p.uint("received").map_err(cbor)?,
      sent: p.uint("sent").map_err(cbor)?,
      down: p.uint("down").map_err(cbor)?,
      up: p.uint("up").map_err(cbor)?,
    });
  }
  Ok(TransferDetails {
    transfer: decode_transfer(fields.take("transfer").map_err(cbor)?)?,
    peers,
    cells: as_bytes(fields.take("cells").map_err(cbor)?, "cells").map_err(cbor)?,
  })
}

fn encode_place(place: &Place) -> Value {
  MapBuilder::new()
    .opt("city", place.city.clone().map(Value::Text))
    .int("latitude", i64::from(place.latitude))
    .int("longitude", i64::from(place.longitude))
    .build()
}

fn decode_place(fields: &mut Fields) -> Result<Option<Place>, NodeError> {
  let Some(place) = fields.take_opt("place") else {
    return Ok(None);
  };
  let mut p = Fields::new(place).map_err(cbor)?;
  let mut degrees = |axis: &str| -> Result<i32, NodeError> {
    i32::try_from(p.int(axis).map_err(cbor)?).map_err(|_| invalid(format!("wrong {axis}")))
  };
  Ok(Some(Place {
    latitude: degrees("latitude")?,
    longitude: degrees("longitude")?,
    city: p.text_opt("city").map_err(cbor)?,
  }))
}

pub(super) fn encode_map(map: &NetworkMap) -> Value {
  let text = |text: &Option<String>| text.clone().map(Value::Text);
  let nodes = map.nodes.iter().map(|node| {
    MapBuilder::new()
      .text("id", &node.id.to_string())
      .opt("address", direct_of(node.route.as_ref()))
      .opt("relay", relay_of(node.route.as_ref()))
      .opt("country", text(&node.country))
      .opt("place", node.place.as_ref().map(encode_place))
      .bool("contact", node.contact)
      .uint("files", node.files)
      .uint("down", node.down)
      .uint("up", node.up)
      .build()
  });
  let relays = map.relays.iter().map(|relay| {
    MapBuilder::new()
      .text("url", &relay.url)
      .opt("country", text(&relay.country))
      .opt("place", relay.place.as_ref().map(encode_place))
      .build()
  });
  MapBuilder::new()
    .opt("country", text(&map.country))
    .opt("place", map.place.as_ref().map(encode_place))
    .bool("cities", map.cities)
    .value("nodes", Value::Array(nodes.collect()))
    .value("relays", Value::Array(relays.collect()))
    .build()
}

pub(super) fn decode_map(value: Value) -> Result<NetworkMap, NodeError> {
  let mut fields = Fields::new(value).map_err(cbor)?;
  let mut nodes = Vec::new();
  for node in fields.array("nodes").map_err(cbor)? {
    let mut n = Fields::new(node).map_err(cbor)?;
    nodes.push(MapNode {
      id: n.text("id").map_err(cbor)?.parse()?,
      route: decode_route(&mut n)?,
      country: n.text_opt("country").map_err(cbor)?,
      place: decode_place(&mut n)?,
      contact: n.bool_opt("contact").map_err(cbor)? == Some(true),
      files: n.uint("files").map_err(cbor)?,
      down: n.uint("down").map_err(cbor)?,
      up: n.uint("up").map_err(cbor)?,
    });
  }
  let mut relays = Vec::new();
  for relay in fields.array("relays").map_err(cbor)? {
    let mut r = Fields::new(relay).map_err(cbor)?;
    relays.push(MapRelay {
      url: r.text("url").map_err(cbor)?,
      country: r.text_opt("country").map_err(cbor)?,
      place: decode_place(&mut r)?,
    });
  }
  Ok(NetworkMap {
    country: fields.text_opt("country").map_err(cbor)?,
    place: decode_place(&mut fields)?,
    cities: fields.bool_opt("cities").map_err(cbor)? == Some(true),
    nodes,
    relays,
  })
}

pub(super) fn encode_seeds(seeds: &[SeedStatus]) -> Value {
  let seeds = seeds.iter().map(|seed| {
    let nodes = seed.nodes.iter().map(|node| {
      MapBuilder::new()
        .bytes("public_key", &node.public_key)
        .opt("address", direct_of(node.route.as_ref()))
        .opt("relay", relay_of(node.route.as_ref()))
        .opt("country", node.country.clone().map(Value::Text))
        .bool("answered", node.answered)
        .build()
    });
    MapBuilder::new()
      .text("seed", &seed.seed)
      .bool("built_in", seed.built_in)
      .value("nodes", Value::Array(nodes.collect()))
      .build()
  });
  Value::Array(seeds.collect())
}

pub(super) fn decode_seeds(values: Vec<Value>) -> Result<Vec<SeedStatus>, NodeError> {
  let node = |value: Value| {
    let mut n = Fields::new(value).map_err(cbor)?;
    Ok(SeedNode {
      public_key: n.hash("public_key").map_err(cbor)?,
      route: decode_route(&mut n)?,
      country: n.text_opt("country").map_err(cbor)?,
      answered: n.bool_opt("answered").map_err(cbor)? == Some(true),
    })
  };
  let seed = |value: Value| {
    let mut s = Fields::new(value).map_err(cbor)?;
    let nodes = s.array("nodes").map_err(cbor)?;
    Ok(SeedStatus {
      seed: s.text("seed").map_err(cbor)?,
      built_in: s.bool_opt("built_in").map_err(cbor)? == Some(true),
      nodes: nodes
        .into_iter()
        .map(node)
        .collect::<Result<_, NodeError>>()?,
    })
  };
  values.into_iter().map(seed).collect()
}

pub(super) fn encode_names_of(names: &NodeNames) -> Value {
  let pairs = names.names.iter().map(|(key, name)| {
    MapBuilder::new()
      .bytes("public_key", key)
      .text("name", name)
      .build()
  });
  MapBuilder::new()
    .value("nodes", Value::Array(pairs.collect()))
    .bool("more", names.more)
    .build()
}

pub(super) fn decode_names_of(value: Value) -> Result<NodeNames, NodeError> {
  let mut fields = Fields::new(value).map_err(cbor)?;
  let pair = |value: Value| {
    let mut n = Fields::new(value).map_err(cbor)?;
    Ok((
      n.hash("public_key").map_err(cbor)?,
      n.text("name").map_err(cbor)?,
    ))
  };
  let nodes = fields.array("nodes").map_err(cbor)?;
  Ok(NodeNames {
    names: nodes
      .into_iter()
      .map(pair)
      .collect::<Result<_, NodeError>>()?,
    more: fields.bool_opt("more").map_err(cbor)? == Some(true),
  })
}
