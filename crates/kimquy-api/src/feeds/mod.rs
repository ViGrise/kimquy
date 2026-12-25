//! The catalogs that guests see, in the forms that other programs read: OPDS
//! for reading apps, and OAI-PMH for the systems of libraries and archives.
//! They tell what the page for guests shows and offer the files it offers.

mod oai;
mod opds;
mod xml;

use std::sync::Arc;

use axum::Router;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use kimquy_catalog::CatalogId;
use kimquy_content::ContentId;
use kimquy_node::{ByTime, GuestError, GuestRecord, Guests};

use crate::http::failure;

/// The routes `/opds`, `/opds/search`, `/opds/search.xml`, `/opds/{catalog}`
/// and `/oai`.
pub(crate) fn router() -> Router<Arc<Guests>> {
  Router::new()
    .route("/opds", get(opds::catalogs))
    .route("/opds/search", get(opds::search))
    .route("/opds/search.xml", get(opds::description))
    .route("/opds/{catalog}", get(opds::catalog))
    .route("/oai", get(oai::answer_get).post(oai::answer_post))
}

/// The answer with a document that `build` writes, which waits for the disk.
async fn document(
  kind: &'static str,
  build: impl FnOnce() -> Result<String, GuestError> + Send + 'static,
) -> Response {
  match tokio::task::spawn_blocking(build).await {
    Ok(Ok(text)) => ([(header::CONTENT_TYPE, kind)], text).into_response(),
    Ok(Err(e)) => crate::guest::refusal(&e),
    Err(_) => failure(StatusCode::INTERNAL_SERVER_ERROR, "the node failed"),
  }
}

/// The address that the request came to, as a proxy in front tells it.
fn address_of(headers: &HeaderMap) -> String {
  let told = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
  let host = told("host")
    .filter(|host| {
      let plain = |b: u8| b.is_ascii_alphanumeric() || b".-:[]_".contains(&b);
      !host.is_empty() && host.bytes().all(plain)
    })
    .unwrap_or("localhost");
  let scheme = match told("x-forwarded-proto") {
    Some("https") => "https",
    _ => "http",
  };
  format!("{scheme}://{host}")
}

/// Where guests download a file.
fn file_path(file: &GuestRecord) -> String {
  format!("/api/files/{}/{}", file.catalog, file.record.content_id)
}

/// A place in a catalog as text, for the address of the next page.
fn place_text((time, content): ByTime) -> String {
  format!("{time}.{content}")
}

fn read_place(text: &str) -> Option<ByTime> {
  let (time, content) = text.split_once('.')?;
  Some((time.parse().ok()?, content.parse::<ContentId>().ok()?))
}

fn read_catalog(text: &str) -> Result<CatalogId, GuestError> {
  text.parse().map_err(|_| GuestError::NotShown)
}

/// `time`, seconds since the Unix epoch, as `2026-12-31T23:59:59Z`.
fn time_text(time: u64) -> String {
  // Days to a civil date, from Howard Hinnant's `civil_from_days`. The format
  // has four digits for the year.
  let time = time.min(253_402_300_799);
  let days = time / 86_400 + 719_468;
  let era = days / 146_097;
  let of_era = days % 146_097;
  let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
  let day_of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
  let shifted = (5 * day_of_year + 2) / 153;
  let day = day_of_year - (153 * shifted + 2) / 5 + 1;
  let month = if shifted < 10 {
    shifted + 3
  } else {
    shifted - 9
  };
  let year = year_of_era + era * 400 + u64::from(month <= 2);
  let (hour, minute, second) = (time / 3600 % 24, time / 60 % 60, time % 60);
  format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// The first second that `text` names, a day such as `2026-12-31` or a time
/// as [`time_text`] writes it, and whether it is a day.
fn read_time(text: &str) -> Option<(u64, bool)> {
  let day = text.get(..10)?;
  let mut parts = day.split('-').map(str::parse::<u64>);
  let (year, month, date) = (
    parts.next()?.ok()?,
    parts.next()?.ok()?,
    parts.next()?.ok()?,
  );
  if year < 1970 || !(1..=12).contains(&month) || !(1..=31).contains(&date) {
    return None;
  }
  // `days_from_civil`, the inverse of the one above.
  let shifted_year = year - u64::from(month <= 2);
  let era = shifted_year / 400;
  let year_of_era = shifted_year % 400;
  let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + date - 1;
  let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
  let midnight = (era * 146_097 + day_of_era - 719_468) * 86_400;
  let is_day = text.len() == 10;
  let time = if is_day {
    midnight
  } else {
    let mut parts = text
      .get(10..)?
      .strip_prefix('T')?
      .strip_suffix('Z')?
      .split(':');
    let mut next = |below: u64| {
      let part: u64 = parts.next()?.parse().ok()?;
      (part < below).then_some(part)
    };
    midnight + next(24)? * 3600 + next(60)? * 60 + next(60)?
  };
  // A day that a month lacks, or another way to write it, comes out different.
  let same = if is_day {
    time_text(time).starts_with(text)
  } else {
    time_text(time) == text
  };
  same.then_some((time, is_day))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn times_are_written_and_read_back() {
    for (time, text) in [
      (0, "1970-01-01T00:00:00Z"),
      (1_709_208_000, "2024-02-29T12:00:00Z"),
      (1_798_761_599, "2026-12-31T23:59:59Z"),
    ] {
      assert_eq!(time_text(time), text);
      assert_eq!(read_time(text), Some((time, false)));
    }
    assert_eq!(read_time("2024-02-29"), Some((1_709_164_800, true)));
    for wrong in [
      "2023-02-29",
      "2024-13-01",
      "2024-1-1",
      "2024-02-29T24:00:00Z",
      "2024-02-29 12:00:00",
      "+024-02-29",
      "ngày mai",
      "",
    ] {
      assert_eq!(read_time(wrong), None, "{wrong}");
    }
  }

  #[test]
  fn the_address_comes_from_the_request_and_carries_no_markup() {
    let headers = |pairs: &[(&'static str, &'static str)]| {
      let mut headers = HeaderMap::new();
      for (name, value) in pairs {
        headers.insert(*name, header::HeaderValue::from_static(value));
      }
      address_of(&headers)
    };
    assert_eq!(headers(&[("host", "a.example:81")]), "http://a.example:81");
    assert_eq!(
      headers(&[("host", "a.example"), ("x-forwarded-proto", "https")]),
      "https://a.example"
    );
    assert_eq!(headers(&[("host", "a\"><b>")]), "http://localhost");
  }
}
