//! Joining the network without a server: invite strings, seed lists and a
//! cache of peers from earlier runs. Any one source that answers is enough.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use ciborium::Value;
use data_encoding::BASE64URL_NOPAD;
use kimquy_content::cbor::{as_array, as_bytes, canonical_bytes, decode_canonical};

use crate::NetError;
use crate::dht::AddressRecord;

const INVITE_PREFIX: &str = "kimquy1:";
/// Peers kept in the cache, newest address record first.
const MAX_CACHED: usize = 200;

/// An invite string for a node: its signed address record, which carries its
/// public key, proof of work, relay and direct addresses. Shared by QR code,
/// message or file, like a Tor bridge line.
pub fn invite(record: &AddressRecord) -> Result<String, NetError> {
  Ok(format!(
    "{INVITE_PREFIX}{}",
    BASE64URL_NOPAD.encode(&record.encode()?)
  ))
}

/// Reads an invite string and verifies the record in it.
pub fn parse_invite(text: &str) -> Result<AddressRecord, NetError> {
  let encoded = text
    .trim()
    .strip_prefix(INVITE_PREFIX)
    .ok_or_else(|| NetError::Config(format!("an invite starts with {INVITE_PREFIX}")))?;
  let bytes = BASE64URL_NOPAD
    .decode(encoded.as_bytes())
    .map_err(|e| NetError::Config(format!("invite: {e}")))?;
  AddressRecord::decode(&bytes)
}

/// Writes the peer cache: signed address records, at most [`MAX_CACHED`].
/// The file is replaced whole, so a crash never leaves half a cache.
pub fn save_peers(path: &Path, peers: &[AddressRecord]) -> Result<(), NetError> {
  // A node cut off from the network knows nobody; its cache is the way back.
  if peers.is_empty() {
    return Ok(());
  }
  let records = peers
    .iter()
    .take(MAX_CACHED)
    .map(|r| r.encode().map(Value::Bytes))
    .collect::<Result<Vec<_>, _>>()?;
  let bytes = canonical_bytes(Value::Array(records))?;
  let temp = path.with_extension("kimquy-tmp");
  let write = || -> io::Result<()> {
    let mut file = fs::File::create(&temp)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    fs::rename(&temp, path)
  };
  write().map_err(|e| NetError::Config(format!("{}: {e}", path.display())))
}

/// Reads the peer cache. Records that no longer verify are skipped; a
/// missing file is an empty cache. Old records stay useful, since nodes
/// often keep their addresses.
pub fn load_peers(path: &Path) -> Result<Vec<AddressRecord>, NetError> {
  let bytes = match fs::read(path) {
    Ok(bytes) => bytes,
    Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
    Err(e) => return Err(NetError::Config(format!("{}: {e}", path.display()))),
  };
  let items = as_array(decode_canonical(&bytes)?, "peer cache")?;
  Ok(
    items
      .into_iter()
      .filter_map(|v| {
        as_bytes(v, "peer")
          .ok()
          .and_then(|b| AddressRecord::decode(&b).ok())
      })
      .collect(),
  )
}
