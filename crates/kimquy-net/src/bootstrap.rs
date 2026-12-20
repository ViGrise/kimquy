//! Joining the network without a server: invite strings, seed lists and a
//! cache of peers from earlier runs. Any one source that answers is enough.

use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::time::Duration;

use ciborium::Value;
use data_encoding::BASE64URL_NOPAD;
use kimquy_content::cbor::{as_array, as_bytes, canonical_bytes, decode_canonical};

use crate::NetError;
use crate::dht::AddressRecord;

const INVITE_PREFIX: &str = "kimquy1:";

/// Seeds of the public Kimquy network: DNS names whose TXT records hold
/// invites, and invites. A node joins through them as well as through the
/// seeds its operator names, unless it runs a private network. An invite
/// stays usable while its node keeps its key and addresses, since joining
/// dials the addresses whatever the record's age; a name lets the list change
/// without a release.
pub const PUBLIC_SEEDS: &[&str] = &[
  // Run by the project; the TXT records list the current seeds.
  "seeds.kimquy.org",
  // The project's node, for when the name cannot be resolved.
  "kimquy1:pWR0aW1lGmsnMGZlYWRkcnOBcTE1Mi41My4xNjkuOTo0NDMzZW5vbmNlGgAR11tpc2lnbmF0dXJlWEBcx3mK3zbBdiA39NpqJHDvwj1a_xfEUWgkmiAYVhO7YU4CSVL_d9P1clEn1sYfqIG-DL7OLjnYmYpR0jLe00MAanB1YmxpY19rZXlYIAEIs2vSt_Pc_Rp2kgQSmpVKVXIOeg_P3DHSVwSznNJ5",
];

/// Relays of the public Kimquy network, used when the operator names none.
pub const PUBLIC_RELAYS: &[&str] = &["https://relay.kimquy.org/"];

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

/// How long a node waits for the TXT records of a seed name.
const TXT_TIMEOUT: Duration = Duration::from_secs(5);

/// A seed as `network.seeds` names it.
#[derive(Debug, Clone)]
pub enum Seed {
  /// An invite string, verified.
  Invite(AddressRecord),
  /// A DNS name whose TXT records hold invite strings.
  Name(String),
}

/// Reads a seed: an invite string, or a DNS name such as `seeds.example.org`.
pub fn parse_seed(text: &str) -> Result<Seed, NetError> {
  let text = text.trim();
  if text.starts_with(INVITE_PREFIX) {
    return parse_invite(text).map(Seed::Invite);
  }
  let name = text.strip_suffix('.').unwrap_or(text);
  let label = |l: &str| {
    !l.is_empty()
      && l.len() <= 63
      && !l.starts_with('-')
      && !l.ends_with('-')
      && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
  };
  if name.len() <= 253 && name.contains('.') && name.split('.').all(label) {
    Ok(Seed::Name(name.to_ascii_lowercase()))
  } else {
    Err(NetError::Config(format!(
      "{text} is neither an invite ({INVITE_PREFIX}...) nor a DNS name"
    )))
  }
}

/// The verified invites in the TXT records of a seed name. A record that is
/// not an invite, or whose signature does not verify, is skipped, so one bad
/// record does not hide the others.
pub fn invites_in_txt(records: impl IntoIterator<Item = String>) -> Vec<AddressRecord> {
  records
    .into_iter()
    .filter_map(|record| parse_invite(&record).ok())
    .collect()
}

/// The address records of `seeds`, looking up the TXT records of seed names
/// when `lookup` allows it. A name that does not resolve adds nothing.
pub async fn resolve_seeds(seeds: &[Seed], lookup: bool) -> Vec<AddressRecord> {
  let resolver = lookup.then(iroh::dns::DnsResolver::new);
  let mut records = Vec::new();
  for seed in seeds {
    match (seed, &resolver) {
      (Seed::Invite(record), _) => records.push(record.clone()),
      (Seed::Name(name), Some(resolver)) => {
        if let Ok(txt) = resolver.lookup_txt(name, TXT_TIMEOUT).await {
          // A long TXT record arrives as several strings; joined, they are one invite.
          records.extend(invites_in_txt(txt.map(|record| record.to_string())));
        }
      }
      (Seed::Name(_), None) => {}
    }
  }
  records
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
