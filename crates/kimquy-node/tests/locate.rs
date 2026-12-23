//! Country and network from IP data files: lookups, the location a holder
//! counts under, and the location a node declares in its holder records.

mod common;

use std::error::Error;
use std::fs;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};

use common::mmdb::{asn, country, database};
use common::{Publisher, record};
use kimquy_node::locate::{IpData, Location};
use kimquy_node::{Node, NodeConfig};

type TestResult = Result<(), Box<dyn Error>>;

/// Country and network files that place loopback in VN, AS64500, and
/// 192.0.2.0/24 in DE, AS64496.
fn ip_files(folder: &Path) -> Result<(PathBuf, PathBuf), Box<dyn Error>> {
  let loopback = Ipv4Addr::new(127, 0, 0, 0);
  let documentation = Ipv4Addr::new(192, 0, 2, 0);
  let countries = folder.join("country.mmdb");
  let networks = folder.join("asn.mmdb");
  fs::write(
    &countries,
    database(
      "DBIP-Country-Lite",
      &[
        (loopback, 8, country("VN")),
        (documentation, 24, country("DE")),
      ],
    ),
  )?;
  fs::write(
    &networks,
    database(
      "DBIP-ASN-Lite",
      &[(loopback, 8, asn(64500)), (documentation, 24, asn(64496))],
    ),
  )?;
  Ok((countries, networks))
}

fn at(country: &str, network: &str) -> Location {
  Location {
    country: Some(country.into()),
    network: Some(network.into()),
  }
}

#[test]
fn ip_data_names_the_country_and_network_of_an_address() -> TestResult {
  let folder = tempfile::tempdir()?;
  let (countries, networks) = ip_files(folder.path())?;
  let data = IpData::open(Some(&countries), Some(&networks), None)?;
  assert_eq!(data.locate("192.0.2.77".parse()?), at("DE", "AS64496"));
  assert_eq!(data.locate("127.0.0.1".parse()?), at("VN", "AS64500"));
  assert_eq!(data.locate("198.51.100.1".parse()?), Location::default());
  assert_eq!(data.locate("2001:db8::1".parse()?), Location::default());
  let unknown_first: [IpAddr; 2] = ["198.51.100.1".parse()?, "192.0.2.1".parse()?];
  assert_eq!(data.locate_any(unknown_first), at("DE", "AS64496"));

  let only_countries = IpData::open(Some(&countries), None, None)?;
  assert_eq!(
    only_countries.locate("192.0.2.77".parse()?),
    Location {
      country: Some("DE".into()),
      network: None
    }
  );
  assert!(IpData::open(Some(&folder.path().join("missing.mmdb")), None, None).is_err());
  Ok(())
}

#[test]
fn a_holder_counts_where_it_was_seen_over_what_it_declared() {
  let seen = at("VN", "AS64500");
  // A holder that declares another place, or none, counts where it was seen.
  assert_eq!(Location::checked(at("DE", "AS64496"), Some(&seen)), seen);
  assert_eq!(Location::checked(Location::default(), Some(&seen)), seen);
  // What the node did not see keeps the declaration.
  let country_only = Location {
    country: Some("VN".into()),
    network: None,
  };
  assert_eq!(
    Location::checked(at("DE", "AS64496"), Some(&country_only)),
    at("VN", "AS64496")
  );
  assert_eq!(
    Location::checked(at("DE", "AS64496"), None),
    at("DE", "AS64496")
  );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_holder_declares_the_location_of_its_address() -> TestResult {
  let folder = tempfile::tempdir()?;
  let (countries, networks) = ip_files(folder.path())?;
  let located_folder = tempfile::tempdir()?;
  let config = NodeConfig::parse(&format!(
    "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n\n[storage]\nquota = \"1 GiB\"\n\n[ip_data]\ncountry_file = {countries:?}\nnetwork_file = {networks:?}\n"
  ))?;
  let located = Node::start(located_folder.path(), config).await?;
  let mut catalog = Publisher::new()?;
  catalog.branch.add(record(1, 100))?;
  catalog.own(located_folder.path())?;
  catalog.commit(located.catalogs(), 1)?;

  // A holder without IP data declares nothing.
  let plain_folder = tempfile::tempdir()?;
  let plain = Node::start(
    plain_folder.path(),
    NodeConfig::parse(&format!(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\nseeds = [\"{}\"]\n\n[catalog.\"{}\"]\nstorage.quota = \"1 GiB\"\n",
      located.network().invite()?,
      catalog.id
    ))?,
  )
  .await?;
  located.upkeep().await?;
  plain.upkeep().await?;

  let records = located.network().dht().holders(catalog.id.0).await;
  let declared = |key: [u8; 32]| {
    records
      .iter()
      .find(|r| r.public_key == key)
      .map(|r| (r.country.clone(), r.network.clone()))
  };
  assert_eq!(
    declared(located.network().public_key()),
    Some((Some("VN".into()), Some("AS64500".into())))
  );
  assert_eq!(declared(plain.network().public_key()), Some((None, None)));
  let contacts = located.overview()?.contact_countries;
  assert_eq!(
    contacts.get("VN"),
    Some(&1),
    "the node places the contact it met: {contacts:?}"
  );
  plain.shutdown().await?;
  located.shutdown().await?;
  Ok(())
}
