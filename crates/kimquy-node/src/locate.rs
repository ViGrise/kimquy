//! Country and network of IP addresses, from IP data files in the MaxMind
//! DB format, such as DB-IP's IP to Country Lite and IP to ASN Lite.
//!
//! A holder declares the country and network of its own address in its
//! holder record. A node that has IP data also looks up the address a
//! holder's packets come from, and counts the holder under what it sees
//! wherever that differs from the declaration (`docs/replication.md`,
//! "Diversity limit").

use std::net::IpAddr;
use std::path::Path;

use maxminddb::{Reader, path};

use crate::NodeError;

/// A country and a network, each when known.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Location {
  /// ISO 3166-1 alpha-2 country code.
  pub country: Option<String>,
  /// Autonomous system, as `AS<number>`.
  pub network: Option<String>,
}

impl Location {
  /// The location a holder counts under: what this node saw, field by
  /// field, and the holder's declaration where the node saw nothing.
  pub fn checked(declared: Location, seen: Option<&Location>) -> Location {
    let Some(seen) = seen else {
      return declared;
    };
    Location {
      country: seen.country.clone().or(declared.country),
      network: seen.network.clone().or(declared.network),
    }
  }

  fn is_empty(&self) -> bool {
    self.country.is_none() && self.network.is_none()
  }
}

/// About where an IP address is, for a map. A guess: the place may be that of
/// the network's operator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
  /// The city, when the file names one.
  pub city: Option<String>,
  /// Thousandths of a degree north.
  pub latitude: i32,
  /// Thousandths of a degree east.
  pub longitude: i32,
}

/// Opened IP data files.
#[derive(Default)]
pub struct IpData {
  country: Option<Reader<Vec<u8>>>,
  network: Option<Reader<Vec<u8>>>,
  city: Option<Reader<Vec<u8>>>,
}

impl IpData {
  /// Opens a country file, a network (ASN) file and a city file, any of
  /// which may be absent.
  pub fn open(
    country: Option<&Path>,
    network: Option<&Path>,
    city: Option<&Path>,
  ) -> Result<Self, NodeError> {
    let read = |file: &Path| {
      Reader::open_readfile(file)
        .map_err(|e| NodeError::Config(format!("cannot read IP data {}: {e}", file.display())))
    };
    Ok(Self {
      country: country.map(read).transpose()?,
      network: network.map(read).transpose()?,
      city: city.map(read).transpose()?,
    })
  }

  /// Whether a city file is open.
  pub fn knows_cities(&self) -> bool {
    self.city.is_some()
  }

  /// About where `ip` is, from the city file.
  pub fn place(&self, ip: IpAddr) -> Option<Place> {
    let found = self.city.as_ref()?.lookup(ip).ok()?;
    let degrees = |axis: &str| -> Option<i32> {
      let value: f64 = found.decode_path(&path!["location", axis]).ok()??;
      (value.abs() <= 180.0).then(|| (value * 1000.0).round() as i32)
    };
    let city: Option<&str> = found.decode_path(&path!["city", "names", "en"]).ok()?;
    Some(Place {
      latitude: degrees("latitude").filter(|latitude| latitude.abs() <= 90_000)?,
      longitude: degrees("longitude")?,
      city: city.filter(|name| !name.is_empty()).map(String::from),
    })
  }

  /// Whether a file that says where holders count is open.
  pub fn is_some(&self) -> bool {
    self.country.is_some() || self.network.is_some()
  }

  /// The location of `ip`; fields the files do not know stay `None`.
  pub fn locate(&self, ip: IpAddr) -> Location {
    let country = self.country.as_ref().and_then(|reader| {
      let found = reader.lookup(ip).ok()?;
      let code: &str = found.decode_path(&path!["country", "iso_code"]).ok()??;
      (code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase())).then(|| code.to_string())
    });
    let network = self.network.as_ref().and_then(|reader| {
      let found = reader.lookup(ip).ok()?;
      let number: u32 = found
        .decode_path(&path!["autonomous_system_number"])
        .ok()??;
      Some(format!("AS{number}"))
    });
    Location { country, network }
  }

  /// The location of the first of `ips` the files know anything about.
  pub fn locate_any(&self, ips: impl IntoIterator<Item = IpAddr>) -> Location {
    ips
      .into_iter()
      .map(|ip| self.locate(ip))
      .find(|location| !location.is_empty())
      .unwrap_or_default()
  }
}

/// The IP addresses of the host in a relay URL, from the system resolver.
pub async fn relay_ips(url: &str) -> Vec<IpAddr> {
  let Ok((host, port)) = kimquy_wire::bridge::relay_endpoint(url) else {
    return Vec::new();
  };
  match tokio::net::lookup_host((host.as_str(), port)).await {
    Ok(addrs) => addrs.map(|a| a.ip()).collect(),
    Err(_) => Vec::new(),
  }
}
