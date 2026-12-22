//! The IP data a node keeps itself while its operator names none: DB-IP's
//! IP to Country Lite and IP to ASN Lite (CC BY 4.0), which DB-IP publishes
//! each month. A node that hides its address reaches DB-IP only through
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
/// The month, `YYYY-MM`, of the files kept.
const MONTH_FILE: &str = "month";
/// Seconds between two downloads while the files of this month are not out.
const EVERY: u64 = 24 * 60 * 60;
/// Seconds between a download that failed and the next.
const RETRY: u64 = 60 * 60;
/// Most bytes a compressed or an uncompressed file may take.
const LIMIT: u64 = 256 << 20;
/// How long the download of one file may take.
const TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// The IP data files the node uses: those the operator names, or else the
/// downloaded ones while `ip_data.download` is on and they are there.
pub(super) fn ip_files(store_folder: &Path, config: &NodeConfig) -> Result<IpDataFiles, NodeError> {
  let named = config.ip_data_files()?;
  if named.0.is_some() || named.1.is_some() || !config.ip_data_download()? {
    return Ok(named);
  }
  let folder = store_folder.join(FOLDER);
  let kept = |name: &str| Some(folder.join(name)).filter(|path| path.is_file());
  Ok((kept(COUNTRY_FILE), kept(NETWORK_FILE)))
}

/// The IP data the node uses, with the files it comes from. A named file that
/// cannot be read is an error of the configuration. A downloaded one is
/// removed, and the next upkeep round downloads it again.
pub(super) fn open(
  store_folder: &Path,
  config: &NodeConfig,
) -> Result<(IpDataFiles, IpData), NodeError> {
  let files = ip_files(store_folder, config)?;
  match IpData::open(files.0.as_deref(), files.1.as_deref()) {
    Ok(opened) => Ok((files, opened)),
    Err(e) if files == config.ip_data_files()? => Err(e),
    Err(_) => {
      for file in [files.0, files.1].into_iter().flatten() {
        let _ = fs::remove_file(file);
      }
      Ok(((None, None), IpData::default()))
    }
  }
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

/// Keeps the files of this month, or of the month before while DB-IP has
/// not published this one yet. Returns whether the files changed.
fn download(
  store_folder: &Path,
  http: &HttpSource,
  base: &str,
  now: u64,
) -> Result<bool, NodeError> {
  let kept = kept_month(store_folder);
  let this = month_of(now);
  let months = [Some(this.clone()), month_before(&this)];
  let mut failed = None;
  for month in months.into_iter().flatten() {
    if kept.as_ref() == Some(&month) {
      return Ok(false);
    }
    let fetched = fetch(http, base, "country", &month)
      .and_then(|country| Ok((country, fetch(http, base, "asn", &month)?)));
    match fetched {
      Ok((country, network)) => {
        let folder = store_folder.join(FOLDER);
        replace_file(&folder.join(COUNTRY_FILE), &country)?;
        replace_file(&folder.join(NETWORK_FILE), &network)?;
        replace_file(&folder.join(MONTH_FILE), month.as_bytes())?;
        return Ok(true);
      }
      Err(e) => failed = Some(e),
    }
  }
  Err(failed.unwrap_or_else(|| NodeError::Unavailable("no month to download".into())))
}

/// The month of the files kept, when both are there.
fn kept_month(store_folder: &Path) -> Option<String> {
  let folder = store_folder.join(FOLDER);
  let both = folder.join(COUNTRY_FILE).is_file() && folder.join(NETWORK_FILE).is_file();
  let month = fs::read_to_string(folder.join(MONTH_FILE)).ok()?;
  both.then_some(month)
}

/// The download of IP data, which runs beside the upkeep rounds: on a slow
/// link it takes minutes, and rounds and the end of the node do not wait.
#[derive(Default)]
pub(super) struct IpDownload {
  /// The time from which the node may begin the next one.
  next: Mutex<u64>,
  /// How the last one ended, until a round takes it: whether the files
  /// changed.
  ended: Arc<Mutex<Option<Result<bool, NodeError>>>>,
}

impl Node {
  /// Uses the IP data of a download that ended, and begins one when the node
  /// keeps its own and has none of this month yet, once a day, or an
  /// hour after one failed. The end of a download wakes the next round.
  pub(super) fn refresh_ip_data(&self) -> Result<(), NodeError> {
    let config = self.config();
    let now = now();
    let ended = lock(&self.ip_download.ended).take();
    if matches!(ended, Some(Err(_))) {
      *lock(&self.ip_download.next) = now + RETRY;
    }
    if ended.transpose()? == Some(true) {
      let opened = open(&self.folder, &config)?;
      *self.ip_data.write().unwrap_or_else(|p| p.into_inner()) = Arc::new(opened);
    }
    let named = config.ip_data_files()?;
    if named.0.is_some() || named.1.is_some() || !config.ip_data_download()? {
      return Ok(());
    }
    if kept_month(&self.folder).as_deref() == Some(month_of(now).as_str()) {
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
      let mut next = lock(&self.ip_download.next);
      if now < *next {
        return Ok(());
      }
      *next = now + EVERY;
    }
    let folder = self.folder.clone();
    let ended = Arc::clone(&self.ip_download.ended);
    let changed = Arc::clone(&self.changed);
    // The runtime waits for its own blocking threads when it stops.
    std::thread::spawn(move || {
      let result = download(&folder, &http, DB_IP, now);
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
    let http = HttpSource::new();
    let (base, asked) = db_ip("2026-11")?;
    assert!(download(store.path(), &http, &base, now)?);
    let (_, data) = open(store.path(), &NodeConfig::parse("")?)?;
    let found = data.locate("192.0.2.7".parse()?);
    assert_eq!(found.country.as_deref(), Some("DE"));
    assert_eq!(found.network.as_deref(), Some("AS64496"));

    lock(&asked).clear();
    assert!(!download(store.path(), &http, &base, now)?);
    let again: Vec<String> = lock(&asked).clone();
    assert_eq!(
      again,
      ["/dbip-country-lite-2026-12.mmdb.gz"],
      "the kept files are not downloaded again"
    );

    let (base, _) = db_ip("2026-12")?;
    assert!(download(store.path(), &http, &base, now)?);
    assert_eq!(kept_month(store.path()).as_deref(), Some("2026-12"));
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
    fs::write(folder.join(MONTH_FILE), "2026-12")?;
    let (files, data) = open(store.path(), &NodeConfig::parse("")?)?;
    assert!(files == (None, None) && !data.is_some());
    assert_eq!(kept_month(store.path()), None, "they are downloaded again");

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
    assert_eq!(files("")?, (Some(kept.join(COUNTRY_FILE)), None));
    assert_eq!(files("[ip_data]\ndownload = false\n")?, (None, None));
    assert_eq!(
      files("[network]\npublic_network = false\n")?,
      (None, None),
      "a private network downloads nothing unless asked"
    );
    assert_eq!(
      files("[ip_data]\nnetwork_file = \"/data/asn.mmdb\"\n")?,
      (None, Some("/data/asn.mmdb".into()))
    );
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
