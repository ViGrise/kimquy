//! Searching the merged views of subscribed catalogs.

use std::collections::BTreeMap;
use std::error::Error;
use std::time::{Duration, Instant};

use kimquy_catalog::{
  Branch, CatalogId, DirectoryEntry, Jurisdictions, KeyId, License, MergedView, PublisherParams,
  Record, RemovalReason, Tombstone,
};
use kimquy_content::ContentId;
use kimquy_erasure::LayoutId;
use kimquy_search::{HitKind, Search, SearchIndex};

type TestResult = Result<(), Box<dyn Error>>;

fn record(n: u8, title: &str, authors: &[&str], language: &str, license: License) -> Record {
  Record {
    content_id: ContentId([n; 32]),
    layout_id: LayoutId([n; 32]),
    size: 1000 + u64::from(n),
    media_type: "text/plain".into(),
    path: format!("van-hoc/{title}.txt")
      .to_lowercase()
      .replace(' ', "-"),
    title: title.into(),
    authors: authors.iter().map(|a| (*a).into()).collect(),
    date: None,
    language: Some(language.into()),
    description: None,
    identifiers: BTreeMap::from([("gutenberg".into(), format!("{n}00"))]),
    sources: Vec::new(),
    license,
    attribution: None,
    replication: PublisherParams::default(),
    replaces: None,
    added: 100,
    time: 100,
    extensions: Vec::new(),
  }
}

fn public_domain() -> License {
  License::PublicDomain {
    basis: "author died 1820".into(),
    jurisdictions: Jurisdictions::everywhere(),
  }
}

fn view<E: kimquy_catalog::Entry>(branch: &Branch<E>) -> MergedView<E> {
  MergedView::new([(KeyId([1; 32]), branch)])
}

fn texts() -> Result<Branch, Box<dyn Error>> {
  let mut branch = Branch::new();
  branch.add(record(
    1,
    "Truyện Kiều",
    &["Nguyễn Du"],
    "vi",
    public_domain(),
  ))?;
  branch.add(record(
    2,
    "Lục Vân Tiên",
    &["Nguyễn Đình Chiểu"],
    "vi",
    public_domain(),
  ))?;
  branch.add(record(
    3,
    "The Tale of Kieu",
    &["Nguyễn Du", "Huỳnh Sanh Thông"],
    "en",
    License::Spdx("CC-BY-4.0".into()),
  ))?;
  Ok(branch)
}

/// Time enough to read every file.
fn soon() -> Instant {
  Instant::now() + Duration::from_secs(600)
}

fn search(text: &str) -> Search {
  Search {
    text: text.into(),
    ..Search::default()
  }
}

fn titles(index: &SearchIndex, query: &Search) -> Result<Vec<String>, Box<dyn Error>> {
  let mut titles: Vec<String> = index.search(query)?.into_iter().map(|h| h.title).collect();
  titles.sort();
  Ok(titles)
}

#[test]
fn typed_words_find_files_without_accents_or_case() -> TestResult {
  let mut index = SearchIndex::in_memory()?;
  let catalog = CatalogId([9; 32]);
  index.update_catalog(catalog, &view(&texts()?), &|_| None, soon())?;

  assert_eq!(
    titles(&index, &search("nguyen du"))?,
    ["The Tale of Kieu", "Truyện Kiều"]
  );
  assert_eq!(
    titles(&index, &search("KIEU nguyen"))?,
    ["The Tale of Kieu", "Truyện Kiều"]
  );
  // Every word must match.
  assert_eq!(titles(&index, &search("kieu chieu"))?, Vec::<String>::new());
  // Paths and identifiers are searched too.
  assert_eq!(titles(&index, &search("luc-van-tien"))?, ["Lục Vân Tiên"]);
  assert_eq!(titles(&index, &search("gutenberg 200"))?, ["Lục Vân Tiên"]);

  let hits = index.search(&search("tien"))?;
  let [hit] = hits.as_slice() else {
    return Err(format!("{hits:?}").into());
  };
  assert_eq!(hit.license, "public-domain");
  assert!(
    matches!(&hit.kind, HitKind::File { path, size: 1002, .. } if path == "van-hoc/lục-vân-tiên.txt")
  );
  Ok(())
}

#[test]
fn filters_narrow_the_results() -> TestResult {
  let mut index = SearchIndex::in_memory()?;
  index.update_catalog(CatalogId([9; 32]), &view(&texts()?), &|_| None, soon())?;
  let mut other = Branch::new();
  other.add(record(
    4,
    "Kieu notes",
    &[],
    "en",
    License::Spdx("CC0-1.0".into()),
  ))?;
  index.update_catalog(CatalogId([8; 32]), &view(&other), &|_| None, soon())?;

  let english = Search {
    language: Some("en".into()),
    ..search("kieu")
  };
  assert_eq!(
    titles(&index, &english)?,
    ["Kieu notes", "The Tale of Kieu"]
  );
  let public = Search {
    license: Some("public-domain".into()),
    ..search("kieu")
  };
  assert_eq!(titles(&index, &public)?, ["Truyện Kiều"]);
  let one_catalog = Search {
    catalog: Some(CatalogId([8; 32])),
    ..search("kieu")
  };
  assert_eq!(titles(&index, &one_catalog)?, ["Kieu notes"]);
  Ok(())
}

#[test]
fn an_update_drops_removed_files_and_survives_reopening() -> TestResult {
  let folder = tempfile::tempdir()?;
  let catalog = CatalogId([9; 32]);
  let other = CatalogId([8; 32]);
  {
    let mut index = SearchIndex::open(folder.path())?;
    index.update_catalog(catalog, &view(&texts()?), &|_| None, soon())?;
    let mut notes = Branch::new();
    notes.add(record(
      4,
      "Kieu notes",
      &[],
      "en",
      License::Spdx("CC0-1.0".into()),
    ))?;
    index.update_catalog(other, &view(&notes), &|_| None, soon())?;

    let mut branch = texts()?;
    branch.remove(Tombstone {
      key: [3; 32],
      reason: RemovalReason::Copyright,
      note: None,
      time: 200,
      extensions: Vec::new(),
    })?;
    index.update_catalog(catalog, &view(&branch), &|_| None, soon())?;
  }
  let mut index = SearchIndex::open(folder.path())?;
  assert_eq!(
    titles(&index, &search("kieu"))?,
    ["Kieu notes", "Truyện Kiều"]
  );

  index.remove_catalog(other)?;
  assert_eq!(titles(&index, &search("kieu"))?, ["Truyện Kiều"]);
  Ok(())
}

#[test]
fn directory_listings_are_searched_apart_from_files() -> TestResult {
  let mut index = SearchIndex::in_memory()?;
  index.update_catalog(CatalogId([9; 32]), &view(&texts()?), &|_| None, soon())?;
  let mut directory = Branch::new();
  directory.add(DirectoryEntry {
    catalog: CatalogId([9; 32]),
    name: "Văn học Việt Nam".into(),
    description: Some("Truyện Kiều và các tác phẩm cổ điển".into()),
    languages: vec!["vi".into()],
    homepage: None,
    license: License::Spdx("CC0-1.0".into()),
    attribution: None,
    added: 100,
    time: 100,
    extensions: Vec::new(),
  })?;
  index.update_directory(CatalogId([7; 32]), &view(&directory))?;

  assert_eq!(titles(&index, &search("truyen kieu"))?, ["Truyện Kiều"]);
  let catalogs = Search {
    catalogs: true,
    ..search("truyen kieu")
  };
  let hits = index.search(&catalogs)?;
  assert_eq!(hits.len(), 1);
  assert!(
    matches!(&hits[0].kind, HitKind::Catalog { catalog_id } if *catalog_id == "09".repeat(32))
  );
  Ok(())
}

#[test]
fn years_and_sizes_filter_files() -> TestResult {
  let mut branch = Branch::new();
  for (n, date) in [(1, "1820"), (2, "1889-07"), (3, "2001-02-03")] {
    let mut book = record(n, &format!("Poems {n}"), &[], "vi", public_domain());
    book.date = Some(date.into());
    branch.add(book)?;
  }
  let mut index = SearchIndex::in_memory()?;
  index.update_catalog(CatalogId([9; 32]), &view(&branch), &|_| None, soon())?;

  let nineteenth = Search {
    years: Some(1801..=1900),
    ..search("poems")
  };
  assert_eq!(titles(&index, &nineteenth)?, ["Poems 1", "Poems 2"]);
  let small = Search {
    size: Some(0..=1002),
    ..search("poems")
  };
  assert_eq!(titles(&index, &small)?, ["Poems 1", "Poems 2"]);
  let both = Search {
    years: Some(1850..=2100),
    size: Some(1002..=u64::MAX),
    ..search("poems")
  };
  assert_eq!(titles(&index, &both)?, ["Poems 2", "Poems 3"]);
  Ok(())
}

#[test]
fn a_reader_searches_while_the_node_holds_the_index() -> TestResult {
  let folder = tempfile::tempdir()?;
  assert!(matches!(
    SearchIndex::open_read_only(folder.path()),
    Err(kimquy_search::SearchError::NotBuilt)
  ));
  let mut writer = SearchIndex::open(folder.path())?;
  writer.update_catalog(CatalogId([9; 32]), &view(&texts()?), &|_| None, soon())?;

  let mut reader = SearchIndex::open_read_only(folder.path())?;
  assert_eq!(titles(&reader, &search("tien"))?, ["Lục Vân Tiên"]);
  assert!(matches!(
    reader.remove_catalog(CatalogId([9; 32])),
    Err(kimquy_search::SearchError::ReadOnly)
  ));
  Ok(())
}

#[test]
fn contents_of_whole_files_are_found_until_the_file_is_released() -> TestResult {
  let folder = tempfile::tempdir()?;
  let path = folder.path().join("kieu.html");
  std::fs::write(
    &path,
    "<p>Tr&#259;m năm trong cõi người ta</p><script>var hidden;</script>",
  )?;
  let mut branch = texts()?;
  let mut page = record(4, "Bản nôm", &[], "vi", public_domain());
  page.media_type = "text/html; charset=utf-8".into();
  branch.add(page)?;
  let mut image = record(5, "Bìa sách", &[], "vi", public_domain());
  image.media_type = "image/png".into();
  branch.add(image)?;
  let view = view(&branch);
  let whole = |content: ContentId| (content.0[0] >= 4).then(|| path.clone());

  let catalog = CatalogId([9; 32]);
  let mut index = SearchIndex::in_memory()?;
  index.update_catalog(catalog, &view, &|_| None, soon())?;
  assert!(titles(&index, &search("tram nam"))?.is_empty());
  // Without time to read it, the file is found by its record alone.
  assert!(!index.update_catalog(catalog, &view, &whole, Instant::now())?);
  assert!(titles(&index, &search("tram nam"))?.is_empty());
  assert_eq!(titles(&index, &search("nom"))?, ["Bản nôm"]);
  // A file that becomes whole later is indexed, though its record is the same.
  index.update_catalog(catalog, &view, &whole, soon())?;
  assert_eq!(titles(&index, &search("tram nam"))?, ["Bản nôm"]);
  assert_eq!(titles(&index, &search("\"cõi người\" nôm"))?, ["Bản nôm"]);
  assert!(titles(&index, &search("hidden"))?.is_empty());

  // Contents are read once: the entry stays as it is when the file is gone
  // from disk but still said to be kept.
  std::fs::remove_file(&path)?;
  index.update_catalog(catalog, &view, &whole, soon())?;
  assert_eq!(titles(&index, &search("tram nam"))?, ["Bản nôm"]);

  index.update_catalog(catalog, &view, &|_| None, soon())?;
  assert!(titles(&index, &search("tram nam"))?.is_empty());
  assert_eq!(titles(&index, &search("nom"))?, ["Bản nôm"]);
  Ok(())
}

#[test]
fn a_search_takes_any_text_and_filters_alone() -> TestResult {
  let mut branch = texts()?;
  // As macOS writes a name: each accent is a character of its own.
  branch.add(record(
    6,
    "Tru\u{65}\u{323}\u{302}n Kie\u{302}\u{300}u ba\u{309}n Nôm",
    &[],
    "vi",
    License::Spdx("CC0-1.0".into()),
  ))?;
  let mut index = SearchIndex::in_memory()?;
  index.update_catalog(CatalogId([9; 32]), &view(&branch), &|_| None, soon())?;
  assert_eq!(titles(&index, &search("kiều nôm"))?.len(), 1);
  assert_eq!(titles(&index, &search("\"ban nom\""))?.len(), 1);
  assert!(titles(&index, &search("\"nom ban\""))?.is_empty());

  // Brackets once nested the query until the stack ran out.
  for hostile in [
    "(".repeat(100_000),
    "NOT ".repeat(50_000),
    "+-[{".repeat(9_999),
  ] {
    titles(&index, &search(&hostile))?;
  }
  let filters = Search {
    license: Some("CC0-1.0".into()),
    ..Search::default()
  };
  assert!(!titles(&index, &filters)?.is_empty());
  Ok(())
}
