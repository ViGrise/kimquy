//! OPDS 1.2: catalogs of publications as Atom feeds, which reading apps open
//! by their address.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::response::Response;
use kimquy_node::{GuestError, GuestRecord, Guests};
use serde::Deserialize;

use super::xml::Xml;
use super::{document, file_path, place_text, read_catalog, read_place, time_text};

const NAVIGATION: &str = "application/atom+xml;profile=opds-catalog;kind=navigation";
const ACQUISITION: &str = "application/atom+xml;profile=opds-catalog;kind=acquisition";
const SEARCH: &str = "application/opensearchdescription+xml";

/// Files on one page of a feed.
const PAGE: usize = 50;

/// Under which name a reading app shows a node without a name.
const NAMELESS: &str = "Kimquy";

/// Begins a feed. `updated` is the time of what changed last in it.
fn feed(id: &str, title: &str, kind: &str, address: &str, updated: u64) -> Xml {
  let mut xml = Xml::new();
  xml.begin(
    "feed",
    &[
      ("xmlns", "http://www.w3.org/2005/Atom"),
      ("xmlns:dc", "http://purl.org/dc/terms/"),
    ],
  );
  xml.element("id", &[], id);
  xml.element("title", &[], title);
  xml.element("updated", &[], &time_text(updated));
  xml.begin("author", &[]);
  xml.element("name", &[], title);
  xml.end();
  link(&mut xml, "self", address, kind);
  link(&mut xml, "start", "/opds", NAVIGATION);
  link(&mut xml, "search", "/opds/search.xml", SEARCH);
  xml
}

fn link(xml: &mut Xml, rel: &str, href: &str, kind: &str) {
  xml.empty("link", &[("rel", rel), ("href", href), ("type", kind)]);
}

/// A file that a guest may download.
fn entry(xml: &mut Xml, file: &GuestRecord) {
  let record = &file.record;
  xml.begin("entry", &[]);
  xml.element(
    "id",
    &[],
    &format!("urn:kimquy:{}:{}", file.catalog, record.content_id),
  );
  xml.element("title", &[], &record.title);
  xml.element("updated", &[], &time_text(record.time));
  xml.element("published", &[], &time_text(record.added));
  for author in &record.authors {
    xml.begin("author", &[]);
    xml.element("name", &[], author);
    xml.end();
  }
  if let Some(date) = &record.date {
    xml.element("dc:issued", &[], date);
  }
  if let Some(language) = &record.language {
    xml.element("dc:language", &[], language);
  }
  for (scheme, id) in &record.identifiers {
    xml.element("dc:identifier", &[], &format!("{scheme}:{id}"));
  }
  let credit = record.attribution.as_ref();
  let rights = credit.map_or_else(
    || record.license.id().to_string(),
    |credit| format!("{} ({credit})", record.license.id()),
  );
  xml.element("rights", &[], &rights);
  if let Some(description) = &record.description {
    xml.element("summary", &[("type", "text")], description);
  }
  xml.empty(
    "link",
    &[
      ("rel", "http://opds-spec.org/acquisition/open-access"),
      ("href", &file_path(file)),
      ("type", &record.media_type),
      ("length", &record.size.to_string()),
    ],
  );
  xml.end();
}

/// The catalogs of the node.
pub(super) async fn catalogs(State(guests): State<Arc<Guests>>) -> Response {
  document(NAVIGATION, move || {
    let mut shown = Vec::new();
    for catalog in guests.catalogs()? {
      let (newest, _) = guests.newest(catalog.catalog, None, 1)?;
      shown.push((catalog, newest.first().map_or(0, |file| file.record.time)));
    }
    let updated = shown.iter().map(|(_, time)| *time).max().unwrap_or(0);
    let name = guests.name().unwrap_or_else(|| NAMELESS.into());
    let mut xml = feed("urn:kimquy:catalogs", &name, NAVIGATION, "/opds", updated);
    for (catalog, updated) in shown {
      xml.begin("entry", &[]);
      xml.element("id", &[], &format!("urn:kimquy:{}", catalog.catalog));
      xml.element("title", &[], &catalog.name);
      xml.element("updated", &[], &time_text(updated));
      if let Some(description) = &catalog.description {
        xml.element("content", &[("type", "text")], description);
      }
      let address = format!("/opds/{}", catalog.catalog);
      link(
        &mut xml,
        "http://opds-spec.org/sort/new",
        &address,
        ACQUISITION,
      );
      xml.end();
    }
    Ok(xml.finish())
  })
  .await
}

#[derive(Deserialize)]
pub(super) struct Page {
  before: Option<String>,
}

/// The files of one catalog that guests may download, the newest first.
pub(super) async fn catalog(
  State(guests): State<Arc<Guests>>,
  Path(catalog): Path<String>,
  Query(page): Query<Page>,
) -> Response {
  document(ACQUISITION, move || {
    let catalog = read_catalog(&catalog)?;
    let before = match &page.before {
      Some(place) => Some(read_place(place).ok_or(GuestError::NotShown)?),
      None => None,
    };
    let known = guests.catalogs()?.into_iter();
    let about = known
      .into_iter()
      .find(|one| one.catalog == catalog)
      .ok_or(GuestError::NotShown)?;
    let (files, next) = guests.newest(catalog, before, PAGE)?;
    let address = format!("/opds/{catalog}");
    let updated = files.first().map_or(0, |file| file.record.time);
    let here = page.before.as_ref().map_or_else(
      || address.clone(),
      |before| format!("{address}?before={before}"),
    );
    let id = format!("urn:kimquy:{catalog}");
    let mut xml = feed(&id, &about.name, ACQUISITION, &here, updated);
    link(&mut xml, "up", "/opds", NAVIGATION);
    if let Some(next) = next {
      let next = format!("{address}?before={}", place_text(next));
      link(&mut xml, "next", &next, ACQUISITION);
    }
    for file in &files {
      entry(&mut xml, file);
    }
    Ok(xml.finish())
  })
  .await
}

#[derive(Deserialize)]
pub(super) struct Words {
  #[serde(default)]
  q: String,
}

/// The files that match words, of all catalogs.
pub(super) async fn search(
  State(guests): State<Arc<Guests>>,
  Query(Words { q }): Query<Words>,
) -> Response {
  document(ACQUISITION, move || {
    let found = guests.search_records(&q)?;
    let updated = found.iter().map(|file| file.record.time).max().unwrap_or(0);
    let mut xml = feed(
      "urn:kimquy:search",
      &q,
      ACQUISITION,
      "/opds/search",
      updated,
    );
    for file in found.iter().filter(|file| file.offered) {
      entry(&mut xml, file);
    }
    Ok(xml.finish())
  })
  .await
}

/// How a reading app asks for a search.
pub(super) async fn description(State(guests): State<Arc<Guests>>) -> Response {
  document(SEARCH, move || {
    let mut xml = Xml::new();
    let namespace = "http://a9.com/-/spec/opensearch/1.1/";
    xml.begin("OpenSearchDescription", &[("xmlns", namespace)]);
    let name = guests.name().unwrap_or_else(|| NAMELESS.into());
    // The format allows 16 characters.
    let short: String = name.chars().take(16).collect();
    xml.element("ShortName", &[], &short);
    xml.element("Description", &[], &name);
    xml.element("InputEncoding", &[], "UTF-8");
    let template = "/opds/search?q={searchTerms}";
    xml.empty("Url", &[("type", ACQUISITION), ("template", template)]);
    Ok(xml.finish())
  })
  .await
}
