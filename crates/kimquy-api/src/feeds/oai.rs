//! OAI-PMH 2.0, by which library systems and search services harvest metadata.
//! Each catalog is a set, each file a record in Dublin Core.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::{RawForm, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::Response;
use kimquy_catalog::CatalogId;
use kimquy_content::ContentId;
use kimquy_node::{ByTime, GuestError, GuestRecord, Guests};

use super::xml::Xml;
use super::{address_of, document, file_path, place_text, read_place, read_time, time_text};

const XML: &str = "text/xml; charset=utf-8";
/// The one form in which records are given.
const DUBLIN_CORE: &str = "oai_dc";
/// What the identifiers of records begin with.
const PREFIX: &str = "oai:kimquy.org:";
/// Records in one answer.
const PAGE: usize = 100;

const NAMESPACE: &str = "http://www.openarchives.org/OAI/2.0/";
const DC_NAMESPACE: &str = "http://www.openarchives.org/OAI/2.0/oai_dc/";
const DC_SCHEMA: &str = "http://www.openarchives.org/OAI/2.0/oai_dc.xsd";
const INSTANCE: &str = "http://www.w3.org/2001/XMLSchema-instance";

/// An error of the protocol: its code, and words for people.
type Refusal = (&'static str, &'static str);

/// Why a request gets no answer.
enum Failure {
  Protocol(Refusal),
  Node(GuestError),
}

impl From<GuestError> for Failure {
  fn from(e: GuestError) -> Self {
    Self::Node(e)
  }
}

impl From<Refusal> for Failure {
  fn from(refusal: Refusal) -> Self {
    Self::Protocol(refusal)
  }
}

const BAD_ARGUMENT: Refusal = (
  "badArgument",
  "The request has an argument that is missing, repeated, unknown or wrong.",
);
const BAD_TOKEN: Refusal = ("badResumptionToken", "This is no token of this repository.");
const BAD_FORMAT: Refusal = (
  "cannotDisseminateFormat",
  "Records are given as oai_dc alone.",
);
const UNKNOWN_ID: Refusal = ("idDoesNotExist", "No record has this identifier.");
const NO_MATCH: Refusal = ("noRecordsMatch", "No record matches.");

pub(super) async fn answer_get(
  State(guests): State<Arc<Guests>>,
  headers: HeaderMap,
  RawQuery(query): RawQuery,
) -> Response {
  answer(guests, &headers, query.unwrap_or_default()).await
}

pub(super) async fn answer_post(
  State(guests): State<Arc<Guests>>,
  headers: HeaderMap,
  RawForm(form): RawForm,
) -> Response {
  let form = String::from_utf8_lossy(&form).into_owned();
  answer(guests, &headers, form).await
}

async fn answer(guests: Arc<Guests>, headers: &HeaderMap, query: String) -> Response {
  let address = address_of(headers);
  document(XML, move || reply(&guests, &address, &query)).await
}

/// The arguments of a request; `None` when one is repeated.
fn arguments(query: &str) -> Option<BTreeMap<String, String>> {
  let mut arguments = BTreeMap::new();
  for pair in query.split('&').filter(|pair| !pair.is_empty()) {
    let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
    let known = arguments.insert(decoded(name)?, decoded(value)?);
    if known.is_some() {
      return None;
    }
  }
  Some(arguments)
}

/// `text` out of the encoding of forms.
fn decoded(text: &str) -> Option<String> {
  let mut bytes = Vec::with_capacity(text.len());
  let mut rest = text.bytes();
  while let Some(byte) = rest.next() {
    bytes.push(match byte {
      b'+' => b' ',
      b'%' => {
        let digit = |b: Option<u8>| char::from(b?).to_digit(16);
        (digit(rest.next())? * 16 + digit(rest.next())?) as u8
      }
      _ => byte,
    });
  }
  String::from_utf8(bytes).ok()
}

fn reply(guests: &Guests, address: &str, query: &str) -> Result<String, GuestError> {
  let now = SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_or(0, |now| now.as_secs());
  let mut xml = Xml::new();
  xml.begin(
    "OAI-PMH",
    &[
      ("xmlns", NAMESPACE),
      ("xmlns:xsi", INSTANCE),
      (
        "xsi:schemaLocation",
        "http://www.openarchives.org/OAI/2.0/ http://www.openarchives.org/OAI/2.0/OAI-PMH.xsd",
      ),
    ],
  );
  xml.element("responseDate", &[], &time_text(now));
  let base = format!("{address}/oai");
  let arguments = arguments(query);
  let answered = match &arguments {
    Some(arguments) => verb(guests, address, arguments),
    None => Err(BAD_ARGUMENT.into()),
  };
  match answered {
    Ok(write) => {
      let of_request: Vec<(&str, &str)> = arguments
        .iter()
        .flatten()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
      xml.element("request", &of_request, &base);
      write(&mut xml);
    }
    // The request is told without its arguments, as the protocol has it for
    // one that is wrong.
    Err(Failure::Protocol((code, words))) => {
      xml.element("request", &[], &base);
      xml.element("error", &[("code", code)], words);
    }
    Err(Failure::Node(e)) => return Err(e),
  }
  Ok(xml.finish())
}

/// Writes the answer to a request that is in order.
type Write<'a> = Box<dyn FnOnce(&mut Xml) + 'a>;

/// Whether `given` has all of `required` and nothing beyond `allowed`.
fn takes(given: &BTreeMap<String, String>, required: &[&str], allowed: &[&str]) -> bool {
  required.iter().all(|name| given.contains_key(*name))
    && given.keys().all(|name| {
      name == "verb" || required.contains(&name.as_str()) || allowed.contains(&name.as_str())
    })
}

fn verb<'a>(
  guests: &'a Guests,
  address: &'a str,
  given: &'a BTreeMap<String, String>,
) -> Result<Write<'a>, Failure> {
  let argument = |name: &str| given.get(name).map(String::as_str);
  let check = |required: &[&str], allowed: &[&str]| {
    if takes(given, required, allowed) {
      Ok(())
    } else {
      Err(Failure::from(BAD_ARGUMENT))
    }
  };
  match argument("verb").unwrap_or_default() {
    "Identify" => {
      check(&[], &[])?;
      identify(guests, address)
    }
    "ListMetadataFormats" => {
      check(&[], &["identifier"])?;
      if let Some(identifier) = argument("identifier") {
        record(guests, identifier)?;
      }
      Ok(Box::new(|xml| {
        xml.begin("ListMetadataFormats", &[]);
        xml.begin("metadataFormat", &[]);
        xml.element("metadataPrefix", &[], DUBLIN_CORE);
        xml.element("schema", &[], DC_SCHEMA);
        xml.element("metadataNamespace", &[], DC_NAMESPACE);
        xml.end();
        xml.end();
      }))
    }
    "ListSets" => {
      check(&[], &["resumptionToken"])?;
      if argument("resumptionToken").is_some() {
        // All sets fit in one answer.
        return Err(BAD_TOKEN.into());
      }
      let catalogs = guests.catalogs()?;
      if catalogs.is_empty() {
        return Err(NO_MATCH.into());
      }
      Ok(Box::new(move |xml| {
        xml.begin("ListSets", &[]);
        for catalog in catalogs {
          xml.begin("set", &[]);
          xml.element("setSpec", &[], &catalog.catalog.to_string());
          xml.element("setName", &[], &catalog.name);
          xml.end();
        }
        xml.end();
      }))
    }
    "GetRecord" => {
      check(&["identifier", "metadataPrefix"], &[])?;
      if argument("metadataPrefix") != Some(DUBLIN_CORE) {
        return Err(BAD_FORMAT.into());
      }
      let file = record(guests, argument("identifier").unwrap_or_default())?;
      Ok(Box::new(move |xml| {
        xml.begin("GetRecord", &[]);
        write_record(xml, &file, address);
        xml.end();
      }))
    }
    "ListRecords" => list(guests, given, "ListRecords", move |xml, file| {
      write_record(xml, file, address);
    }),
    "ListIdentifiers" => list(guests, given, "ListIdentifiers", write_header),
    _ => Err(Failure::Protocol((
      "badVerb",
      "The request names no verb of OAI-PMH, or more than one.",
    ))),
  }
}

fn identify<'a>(guests: &Guests, address: &'a str) -> Result<Write<'a>, Failure> {
  let catalogs = guests.catalogs()?;
  let mut earliest = None;
  for catalog in &catalogs {
    let first = guests.records(catalog.catalog, 0..=u64::MAX, None, 1)?;
    let time = first.first().map(|file| file.record.time);
    earliest = earliest.into_iter().chain(time).min();
  }
  let contact = catalogs.iter().map(|c| c.contact.clone());
  let contact = contact.into_iter().find(|contact| contact.contains('@'));
  let name = guests.name().unwrap_or_else(|| "Kimquy".into());
  Ok(Box::new(move |xml| {
    xml.begin("Identify", &[]);
    xml.element("repositoryName", &[], &name);
    xml.element("baseURL", &[], &format!("{address}/oai"));
    xml.element("protocolVersion", &[], "2.0");
    // The protocol asks for one, and a catalog may have a page as its contact.
    let host = address.split_once("//").map_or(address, |(_, host)| host);
    let host = host.rsplit_once(':').map_or(host, |(name, _)| name);
    let contact = contact.unwrap_or_else(|| format!("postmaster@{host}"));
    xml.element("adminEmail", &[], &contact);
    xml.element("earliestDatestamp", &[], &time_text(earliest.unwrap_or(0)));
    xml.element("deletedRecord", &[], "no");
    xml.element("granularity", &[], "YYYY-MM-DDThh:mm:ssZ");
    xml.end();
  }))
}

/// The record that `identifier` names.
fn record(guests: &Guests, identifier: &str) -> Result<GuestRecord, Failure> {
  let ids = identifier
    .strip_prefix(PREFIX)
    .and_then(|rest| rest.split_once('/'));
  let parsed = ids.and_then(|(catalog, content)| {
    Some((
      catalog.parse::<CatalogId>().ok()?,
      content.parse::<ContentId>().ok()?,
    ))
  });
  let (catalog, content) = parsed.ok_or(UNKNOWN_ID)?;
  match guests.record(catalog, content) {
    Err(GuestError::NotShown) => Err(UNKNOWN_ID.into()),
    found => Ok(found?),
  }
}

/// Which records a harvester wants, and how far it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Harvest {
  set: Option<CatalogId>,
  from: u64,
  until: u64,
  /// The catalog it is in, and the last record of it that it has.
  at: Option<(CatalogId, ByTime)>,
}

impl Harvest {
  /// The first request of a harvest.
  fn read(given: &BTreeMap<String, String>) -> Result<Self, Failure> {
    let allowed = ["from", "until", "set"];
    if !takes(given, &["metadataPrefix"], &allowed) {
      return Err(BAD_ARGUMENT.into());
    }
    if given.get("metadataPrefix").map(String::as_str) != Some(DUBLIN_CORE) {
      return Err(BAD_FORMAT.into());
    }
    let time = |name: &str| -> Result<Option<(u64, bool)>, Refusal> {
      given
        .get(name)
        .map(|text| read_time(text).ok_or(BAD_ARGUMENT))
        .transpose()
    };
    let (from, until) = (time("from")?, time("until")?);
    if let (Some((from, from_day)), Some((until, until_day))) = (from, until)
      && (from_day != until_day || from > until)
    {
      return Err(BAD_ARGUMENT.into());
    }
    let set = given
      .get("set")
      .map(|set| set.parse().map_err(|_| NO_MATCH));
    Ok(Self {
      set: set.transpose()?,
      from: from.map_or(0, |(time, _)| time),
      // A day lasts until its end.
      until: until.map_or(u64::MAX, |(time, day)| time + if day { 86_399 } else { 0 }),
      at: None,
    })
  }

  /// The token that goes on after the record `last` of `catalog`.
  fn token(self, catalog: CatalogId, last: ByTime) -> String {
    let set = self.set.map(|set| set.to_string()).unwrap_or_default();
    format!(
      "{set}_{}_{}_{catalog}_{}",
      self.from,
      self.until,
      place_text(last)
    )
  }

  fn from_token(token: &str) -> Option<Self> {
    let mut parts = token.split('_');
    let set = match parts.next()? {
      "" => None,
      set => Some(set.parse().ok()?),
    };
    let harvest = Self {
      set,
      from: parts.next()?.parse().ok()?,
      until: parts.next()?.parse().ok()?,
      at: Some((parts.next()?.parse().ok()?, read_place(parts.next()?)?)),
    };
    parts.next().is_none().then_some(harvest)
  }
}

fn list<'a>(
  guests: &Guests,
  given: &BTreeMap<String, String>,
  verb: &'static str,
  write: impl Fn(&mut Xml, &GuestRecord) + 'a,
) -> Result<Write<'a>, Failure> {
  let harvest = match given.get("resumptionToken") {
    Some(_) if !takes(given, &["resumptionToken"], &[]) => return Err(BAD_ARGUMENT.into()),
    Some(token) => Harvest::from_token(token).ok_or(BAD_TOKEN)?,
    None => Harvest::read(given)?,
  };
  let mut catalogs: Vec<CatalogId> = guests.catalogs()?.iter().map(|c| c.catalog).collect();
  // The order of catalogs has to stay the same from one page to the next.
  catalogs.sort_unstable();
  let mut files = Vec::new();
  for catalog in catalogs {
    if harvest.set.is_some_and(|set| set != catalog)
      || harvest.at.is_some_and(|(at, _)| catalog < at)
    {
      continue;
    }
    let after = harvest.at.filter(|(at, _)| *at == catalog);
    // One more than a page tells whether another follows.
    let most = PAGE + 1 - files.len();
    let times = harvest.from..=harvest.until;
    files.extend(guests.records(catalog, times, after.map(|(_, last)| last), most)?);
    if files.len() > PAGE {
      break;
    }
  }
  if files.is_empty() {
    return Err(NO_MATCH.into());
  }
  let more = files.len() > PAGE;
  files.truncate(PAGE);
  Ok(Box::new(move |xml| {
    xml.begin(verb, &[]);
    for file in &files {
      write(xml, file);
    }
    match files.last().filter(|_| more) {
      Some(last) => {
        let place = (last.record.time, last.record.content_id);
        xml.element("resumptionToken", &[], &harvest.token(last.catalog, place));
      }
      // The last page of a list that had several ends it with an empty one.
      None if harvest.at.is_some() => xml.empty("resumptionToken", &[]),
      None => {}
    }
    xml.end();
  }))
}

fn write_header(xml: &mut Xml, file: &GuestRecord) {
  let (catalog, content) = (file.catalog, file.record.content_id);
  xml.begin("header", &[]);
  xml.element("identifier", &[], &format!("{PREFIX}{catalog}/{content}"));
  xml.element("datestamp", &[], &time_text(file.record.time));
  xml.element("setSpec", &[], &catalog.to_string());
  xml.end();
}

fn write_record(xml: &mut Xml, file: &GuestRecord, address: &str) {
  let record = &file.record;
  xml.begin("record", &[]);
  write_header(xml, file);
  xml.begin("metadata", &[]);
  xml.begin(
    "oai_dc:dc",
    &[
      ("xmlns:oai_dc", DC_NAMESPACE),
      ("xmlns:dc", "http://purl.org/dc/elements/1.1/"),
      ("xmlns:xsi", INSTANCE),
      (
        "xsi:schemaLocation",
        "http://www.openarchives.org/OAI/2.0/oai_dc/ http://www.openarchives.org/OAI/2.0/oai_dc.xsd",
      ),
    ],
  );
  xml.element("dc:title", &[], &record.title);
  for author in &record.authors {
    xml.element("dc:creator", &[], author);
  }
  if let Some(description) = &record.description {
    xml.element("dc:description", &[], description);
  }
  if let Some(date) = &record.date {
    xml.element("dc:date", &[], date);
  }
  xml.element("dc:format", &[], &record.media_type);
  if file.offered {
    let place = format!("{address}{}", file_path(file));
    xml.element("dc:identifier", &[], &place);
  }
  for (scheme, id) in &record.identifiers {
    xml.element("dc:identifier", &[], &format!("{scheme}:{id}"));
  }
  if let Some(language) = &record.language {
    xml.element("dc:language", &[], language);
  }
  xml.element("dc:rights", &[], record.license.id());
  if let Some(credit) = &record.attribution {
    xml.element("dc:rights", &[], credit);
  }
  xml.end();
  xml.end();
  xml.end();
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_token_carries_the_harvest_and_nothing_else_is_one() {
    let harvest = Harvest {
      set: Some(CatalogId([1; 32])),
      from: 5,
      until: u64::MAX,
      at: None,
    };
    let last = (77, ContentId([9; 32]));
    let token = harvest.token(CatalogId([1; 32]), last);
    let read = Harvest::from_token(&token);
    let at = Some((CatalogId([1; 32]), last));
    assert_eq!(read, Some(Harvest { at, ..harvest }));
    let longer = format!("{token}_1");
    for wrong in ["", "x", "____", &token[1..], &longer] {
      assert_eq!(Harvest::from_token(wrong), None, "{wrong}");
    }
  }

  #[test]
  fn arguments_are_decoded_and_none_is_given_twice() {
    let given =
      arguments("verb=GetRecord&identifier=oai%3Akimquy.org%3Aa%2Fb+c").unwrap_or_default();
    assert_eq!(given["identifier"], "oai:kimquy.org:a/b c");
    assert!(arguments("verb=Identify&verb=Identify").is_none());
    assert!(arguments("verb=%zz").is_none());
  }

  #[test]
  fn a_day_lasts_until_its_end_and_both_ends_are_written_alike() {
    let read = |from: &str, until: &str| {
      let given = [
        ("metadataPrefix", DUBLIN_CORE),
        ("from", from),
        ("until", until),
      ];
      let given = given.map(|(name, value)| (name.to_string(), value.to_string()));
      Harvest::read(&given.into()).ok()
    };
    let day = read("1970-01-02", "1970-01-02");
    assert_eq!(day.map(|h| (h.from, h.until)), Some((86_400, 172_799)));
    assert_eq!(read("1970-01-02", "1970-01-03T00:00:00Z"), None);
    assert_eq!(read("1970-01-03", "1970-01-02"), None);
  }
}
