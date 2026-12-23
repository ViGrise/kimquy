//! The IP data a node keeps itself while its operator names none: DB-IP's
//! IP to Country Lite and IP to ASN Lite, and for the map IP to City Lite
//! (CC BY 4.0), which DB-IP publishes each month. A node that hides its address reaches DB-IP only through
//! `sources.http.proxy`, so its packets go to its relays alone otherwise.

use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kimquy_content::replace_file;
use kimquy_sources::HttpSource;

use super::{Node, now};
use crate::config::IpDataFiles;
use crate::locate::IpData;
use crate::{NodeConfig, NodeError, lock};

/// Where DB-IP publishes the files.
const DB_IP: &str = "https://download.db-ip.com/free";
/// Folder in the store folder for the downloaded files.
const FOLDER: &str = "ip-data";
const COUNTRY_FILE: &str = "dbip-country-lite.mmdb";
const NETWORK_FILE: &str = "dbip-asn-lite.mmdb";
const CITY_FILE: &str = "dbip-city-lite.mmdb";

/// Files that are downloaded together.
struct FileSet {
  /// How DB-IP names each kind, and its file here.
  files: &'static [(&'static str, &'static str)],
  /// File with the month, `YYYY-MM`, of the ones kept.
  month: &'static str,
}

/// Where holders count.
const LOCATIONS: FileSet = FileSet {
  files: &[("country", COUNTRY_FILE), ("asn", NETWORK_FILE)],
  month: "month",
};
/// Where the map shows them.
const CITIES: FileSet = FileSet {
  files: &[("city", CITY_FILE)],
  month: "city-month",
};
/// Seconds between two downloads while the files of this month are not out.
const EVERY: u64 = 24 * 60 * 60;
/// Seconds between a download that failed and the next.
const RETRY: u64 = 60 * 60;
/// Most bytes a compressed or an uncompressed file may take.
const LIMIT: u64 = 256 << 20;
/// How long the download of one file may take. The largest has 60 MB.
const TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// The IP data files the node uses: those the operator names, or else the
/// downloaded ones that are there, of the kinds the options ask for.
pub(super) fn ip_files(store_folder: &Path, config: &NodeConfig) -> Result<IpDataFiles, NodeError> {
  let mut files = config.ip_data_files()?;
  let folder = store_folder.join(FOLDER);
  let kept = |name: &str| Some(folder.join(name)).filter(|path| path.is_file());
  if downloads(&LOCATIONS, config)? {
    files.country = kept(COUNTRY_FILE);
    files.network = kept(NETWORK_FILE);
  }
  if downloads(&CITIES, config)? {
    files.city = kept(CITY_FILE);
  }
  Ok(files)
}

/// Whether the node keeps the files of `set` itself.
fn downloads(set: &FileSet, config: &NodeConfig) -> Result<bool, NodeError> {
  let named = config.ip_data_files()?;
  Ok(if set.month == CITIES.month {
    config.ip_data_city()? && named.city.is_none()
  } else {
    config.ip_data_download()? && named.country.is_none() && named.network.is_none()
  })
}

/// The IP data the node uses, with the files it comes from. A named file that
/// cannot be read is an error of the configuration. Downloaded ones are
/// removed, and the next upkeep round downloads them again.
pub(super) fn open(
  store_folder: &Path,
  config: &NodeConfig,
) -> Result<(IpDataFiles, IpData), NodeError> {
  let mut files = ip_files(store_folder, config)?;
  let read = |files: &IpDataFiles| {
    let (country, network) = (files.country.as_deref(), files.network.as_deref());
    IpData::open(country, network, files.city.as_deref())
  };
  loop {
    let error = match read(&files) {
      Ok(opened) => return Ok((files, opened)),
      Err(e) => e,
    };
    // The files of one kind may be damaged while the others are not.
    let mut dropped = false;
    let locations = IpDataFiles {
      city: None,
      ..files.clone()
    };
    if downloads(&LOCATIONS, config)? && read(&locations).is_err() {
      remove(&LOCATIONS, store_folder);
      (files.country, files.network) = (None, None);
      dropped = true;
    }
    let city = IpDataFiles {
      city: files.city.clone(),
      ..IpDataFiles::default()
    };
    if downloads(&CITIES, config)? && read(&city).is_err() {
      remove(&CITIES, store_folder);
      files.city = None;
      dropped = true;
    }
    if !dropped {
      return Err(error);
    }
  }
}

/// Removes the downloaded files of `set`.
fn remove(set: &FileSet, store_folder: &Path) {
  let folder = store_folder.join(FOLDER);
  for (_, name) in set.files {
    let _ = fs::remove_file(folder.join(name));
  }
  let _ = fs::remove_file(folder.join(set.month));
}

/// The month of `time`, seconds since the Unix epoch, as `YYYY-MM` in UTC.
fn month_of(time: u64) -> String {
  // Days to a civil date, from Howard Hinnant's `civil_from_days`.
  let days = (time / 86_400) as i64 + 719_468;
  let era = days.div_euclid(146_097);
  let of_era = days - era * 146_097;
  let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
  let day_of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
  let shifted = (5 * day_of_year + 2) / 153;
  let month = if shifted < 10 {
    shifted + 3
  } else {
    shifted - 9
  };
  let year = year_of_era + era * 400 + i64::from(month <= 2);
  format!("{year:04}-{month:02}")
}

/// The month before `month`, both `YYYY-MM`.
fn month_before(month: &str) -> Option<String> {
  let (year, month) = month.split_once('-')?;
  let (year, month): (i64, i64) = (year.parse().ok()?, month.parse().ok()?);
  Some(match month {
    1 => format!("{:04}-12", year - 1),
    _ => format!("{year:04}-{:02}", month - 1),
  })
}

/// Downloads one file of `month`, uncompresses it and checks that it reads
/// as IP data.
fn fetch(http: &HttpSource, base: &str, kind: &str, month: &str) -> Result<Vec<u8>, NodeError> {
  let unavailable = |e: String| NodeError::Unavailable(format!("DB-IP {kind} {month}: {e}"));
  let url = format!("{base}/dbip-{kind}-lite-{month}.mmdb.gz");
  let packed = http
    .get(&url, LIMIT, TIMEOUT)
    .map_err(|e| unavailable(e.to_string()))?;
  let mut bytes = Vec::new();
  flate2::read::GzDecoder::new(&packed[..])
    .take(LIMIT)
    .read_to_end(&mut bytes)
    .map_err(|e| unavailable(e.to_string()))?;
  maxminddb::Reader::from_source(&bytes[..]).map_err(|e| unavailable(e.to_string()))?;
  Ok(bytes)
}

/// Keeps the files of `set` of this month, or of the month before while DB-IP
/// has not published this one yet. Returns whether the files changed.
fn download(
  set: &FileSet,
  store_folder: &Path,
  http: &HttpSource,
  base: &str,
  now: u64,
) -> Result<bool, NodeError> {
  let kept = kept_month(set, store_folder);
  let this = month_of(now);
  let months = [Some(this.clone()), month_before(&this)];
  let mut failed = None;
  for month in months.into_iter().flatten() {
    if kept.as_ref() == Some(&month) {
      return Ok(false);
    }
    let fetched: Result<Vec<_>, NodeError> = set
      .files
      .iter()
      .map(|(kind, name)| Ok((name, fetch(http, base, kind, &month)?)))
      .collect();
    match fetched {
      Ok(files) => {
        let folder = store_folder.join(FOLDER);
        for (name, bytes) in files {
          replace_file(&folder.join(name), &bytes)?;
        }
        replace_file(&folder.join(set.month), month.as_bytes())?;
        return Ok(true);
      }
      Err(e) => failed = Some(e),
    }
  }
  Err(failed.unwrap_or_else(|| NodeError::Unavailable("no month to download".into())))
}

/// The month of the files of `set` kept, when all are there.
fn kept_month(set: &FileSet, store_folder: &Path) -> Option<String> {
  let folder = store_folder.join(FOLDER);
  let all = set
    .files
    .iter()
    .all(|(_, name)| folder.join(name).is_file());
  let month = fs::read_to_string(folder.join(set.month)).ok()?;
  all.then_some(month)
}

/// The downloads of IP data.
#[derive(Default)]
pub(super) struct IpDownloads {
  locations: IpDownload,
  cities: IpDownload,
}

/// The download of one set of files, which runs beside the upkeep rounds: on
/// a slow link it takes minutes, and rounds and the end of the node do not
/// wait.
#[derive(Default)]
struct IpDownload {
  /// The time from which the node may begin the next one.
  next: Mutex<u64>,
  /// How the last one ended, until a round takes it: whether the files
  /// changed.
  ended: Arc<Mutex<Option<Result<bool, NodeError>>>>,
}

impl Node {
  /// Keeps the IP data that the options ask for up to date, and removes the
  /// downloaded cities once the map uses none.
  pub(super) fn refresh_ip_data(&self) -> Result<(), NodeError> {
    let locations = self.refresh_files(&LOCATIONS, &self.ip_download.locations);
    let cities = self.refresh_files(&CITIES, &self.ip_download.cities);
    if !downloads(&CITIES, &self.config())? {
      remove(&CITIES, &self.folder);
    }
    locations.and(cities)
  }

  /// Uses the files of a download that ended, and begins one when the node
  /// keeps the files of `set` itself and has none of this month yet, once a
  /// day, or an hour after one failed. The end of a download wakes the next
  /// round.
  fn refresh_files(
    &self,
    set: &'static FileSet,
    ip_download: &IpDownload,
  ) -> Result<(), NodeError> {
    let config = self.config();
    let now = now();
    let ended = lock(&ip_download.ended).take();
    if matches!(ended, Some(Err(_))) {
      *lock(&ip_download.next) = now + RETRY;
    }
    if ended.transpose()? == Some(true) {
      let opened = open(&self.folder, &config)?;
      *self.ip_data.write().unwrap_or_else(|p| p.into_inner()) = Arc::new(opened);
    }
    if !downloads(set, &config)? {
      // Turned on again, the files are missing and wanted at once.
      *lock(&ip_download.next) = 0;
      return Ok(());
    }
    if kept_month(set, &self.folder).as_deref() == Some(month_of(now).as_str()) {
      return Ok(());
    }
    let hides_address = self.relay_proxy.is_some() || self.wire.is_some();
    let http = match config.http_proxy()? {
      Some(proxy) => HttpSource::through(&proxy)
        .map_err(|e| NodeError::Config(format!("sources.http.proxy: {e}")))?,
      None if hides_address => return Ok(()),
      None => HttpSource::new(),
    };
    {
      let mut next = lock(&ip_download.next);
      if now < *next {
        return Ok(());
      }
      *next = now + EVERY;
    }
    let folder = self.folder.clone();
    let ended = Arc::clone(&ip_download.ended);
    let changed = Arc::clone(&self.changed);
    // The runtime waits for its own blocking threads when it stops.
    std::thread::spawn(move || {
      let result = download(set, &folder, &http, DB_IP, now);
      *lock(&ended) = Some(result);
      changed.notify_one();
    });
    Ok(())
  }
}

#[cfg(test)]
#[path = "../../tests/common/mmdb.rs"]
mod mmdb;

#[cfg(test)]
mod tests {
  use std::io::{BufRead, BufReader, Write};
  use std::net::{Ipv4Addr, TcpListener};

  use super::*;

  type TestResult = Result<(), Box<dyn std::error::Error>>;
  type Asked = Arc<Mutex<Vec<String>>>;

  /// Serves the files of `month` that place 192.0.2.0/24 in DE, AS64496, and
  /// 404 for any other. Returns the address and the paths asked for.
  fn db_ip(month: &'static str) -> Result<(String, Asked), Box<dyn std::error::Error>> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let base = format!("http://{}", listener.local_addr()?);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&asked);
    std::thread::spawn(move || {
      for stream in listener.incoming().flatten() {
        let mut lines = BufReader::new(&stream).lines().map_while(Result::ok);
        let request = lines.next().unwrap_or_default();
        let _ = lines.take_while(|line| !line.is_empty()).count();
        let path = request.split(' ').nth(1).unwrap_or_default().to_string();
        let at = Ipv4Addr::new(192, 0, 2, 0);
        let body = if !path.contains(month) {
          None
        } else if path.contains("country") {
          Some(mmdb::database("Country", &[(at, 24, mmdb::country("DE"))]))
        } else if path.contains("city") {
          let berlin = mmdb::city("Berlin", 52.52, 13.405);
          Some(mmdb::database("City", &[(at, 24, berlin)]))
        } else {
          Some(mmdb::database("ASN", &[(at, 24, mmdb::asn(64496))]))
        };
        lock(&record).push(path);
        let status = if body.is_some() {
          "200 OK"
        } else {
          "404 Not Found"
        };
        let mut packed = flate2::write::GzEncoder::new(Vec::new(), Default::default());
        let _ = packed.write_all(&body.unwrap_or_default());
        let packed = packed.finish().unwrap_or_default();
        let mut stream = &stream;
        let _ = write!(
          stream,
          "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
          packed.len()
        );
        let _ = stream.write_all(&packed);
      }
    });
    Ok((base, asked))
  }

  #[test]
  fn the_files_of_the_month_before_serve_until_this_month_is_out() -> TestResult {
    // 2026-12-31 23:59 UTC, while the server has the files of November.
    let now = 1_798_761_599;
    let store = tempfile::tempdir()?;
    let http = HttpSource::with_local_addresses();
    let (base, asked) = db_ip("2026-11")?;
    assert!(download(&LOCATIONS, store.path(), &http, &base, now)?);
    let (_, data) = open(store.path(), &NodeConfig::parse("")?)?;
    let found = data.locate("192.0.2.7".parse()?);
    assert_eq!(found.country.as_deref(), Some("DE"));
    assert_eq!(found.network.as_deref(), Some("AS64496"));

    lock(&asked).clear();
    assert!(!download(&LOCATIONS, store.path(), &http, &base, now)?);
    let again: Vec<String> = lock(&asked).clone();
    assert_eq!(
      again,
      ["/dbip-country-lite-2026-12.mmdb.gz"],
      "the kept files are not downloaded again"
    );

    let (base, _) = db_ip("2026-12")?;
    assert!(download(&LOCATIONS, store.path(), &http, &base, now)?);
    assert_eq!(
      kept_month(&LOCATIONS, store.path()).as_deref(),
      Some("2026-12")
    );
    Ok(())
  }

  #[test]
  fn a_damaged_downloaded_file_is_dropped_and_a_damaged_named_one_refused() -> TestResult {
    let store = tempfile::tempdir()?;
    let folder = store.path().join(FOLDER);
    fs::create_dir_all(&folder)?;
    for name in [COUNTRY_FILE, NETWORK_FILE] {
      fs::write(folder.join(name), "damaged")?;
    }
    fs::write(folder.join(LOCATIONS.month), "2026-12")?;
    let (files, data) = open(store.path(), &NodeConfig::parse("")?)?;
    assert!(files == IpDataFiles::default() && !data.is_some());
    assert_eq!(
      kept_month(&LOCATIONS, store.path()),
      None,
      "they are downloaded again"
    );

    let named = store.path().join("named.mmdb");
    fs::write(&named, "damaged")?;
    let config = NodeConfig::parse(&format!("[ip_data]\ncountry_file = {named:?}\n"))?;
    assert!(open(store.path(), &config).is_err());
    assert!(named.exists());
    Ok(())
  }

  #[test]
  fn the_node_uses_named_files_over_downloaded_ones() -> TestResult {
    let store = tempfile::tempdir()?;
    let kept = store.path().join(FOLDER);
    fs::create_dir_all(&kept)?;
    fs::write(kept.join(COUNTRY_FILE), b"")?;
    let files = |text: &str| -> Result<IpDataFiles, Box<dyn std::error::Error>> {
      Ok(ip_files(store.path(), &NodeConfig::parse(text)?)?)
    };
    let only_country = IpDataFiles {
      country: Some(kept.join(COUNTRY_FILE)),
      ..IpDataFiles::default()
    };
    assert_eq!(files("")?, only_country);
    let none = IpDataFiles::default();
    assert_eq!(files("[ip_data]\ndownload = false\n")?, none);
    assert_eq!(
      files("[network]\npublic_network = false\n")?,
      none,
      "a private network downloads nothing unless asked"
    );
    let only_network = IpDataFiles {
      network: Some("/data/asn.mmdb".into()),
      ..IpDataFiles::default()
    };
    assert_eq!(
      files("[ip_data]\nnetwork_file = \"/data/asn.mmdb\"\n")?,
      only_network
    );
    Ok(())
  }

  #[test]
  fn cities_are_downloaded_on_their_own_and_a_damaged_file_costs_no_other() -> TestResult {
    let now = 1_798_761_599;
    let store = tempfile::tempdir()?;
    let http = HttpSource::with_local_addresses();
    let (base, _) = db_ip("2026-12")?;
    let on = NodeConfig::parse("[ip_data]\ncity = true\n")?;
    let ip = "192.0.2.7".parse()?;
    assert!(download(&LOCATIONS, store.path(), &http, &base, now)?);
    assert!(download(&CITIES, store.path(), &http, &base, now)?);
    let place = open(store.path(), &on)?.1.place(ip).ok_or("no place")?;
    assert_eq!(place.city.as_deref(), Some("Berlin"));
    assert_eq!((place.latitude, place.longitude), (52_520, 13_405));
    // Off, which is the default, the map knows no cities.
    let off = open(store.path(), &NodeConfig::parse("")?)?.1;
    assert!(!off.knows_cities() && off.is_some());

    fs::write(store.path().join(FOLDER).join(CITY_FILE), "damaged")?;
    let data = open(store.path(), &on)?.1;
    assert!(!data.knows_cities());
    assert_eq!(data.locate(ip).country.as_deref(), Some("DE"));
    assert_eq!(kept_month(&CITIES, store.path()), None);
    Ok(())
  }

  #[test]
  fn months_are_named_as_db_ip_names_its_files() {
    assert_eq!(month_of(0), "1970-01");
    // 2024-02-29 12:00 UTC and 2026-12-31 23:59 UTC.
    assert_eq!(month_of(1_709_208_000), "2024-02");
    assert_eq!(month_of(1_798_761_599), "2026-12");
    assert_eq!(month_before("2027-01").as_deref(), Some("2026-12"));
    assert_eq!(month_before("2026-10").as_deref(), Some("2026-09"));
  }
}
