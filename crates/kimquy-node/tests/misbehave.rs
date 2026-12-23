//! Local reputation: a holder that sends a shard that fails its hash loses
//! standing at once, and an external source that sends bytes that fail the
//! layout is not asked again for that file.

use std::error::Error;
use std::fs;
use std::io;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use kimquy_catalog::{CatalogId, License, PublisherParams, SourceRef};
use kimquy_erasure::{CodingParams, HeldShards, ShardId};
use kimquy_net::{AddressMode, NetConfig, Network, Provider};
use kimquy_node::locate::Location;
use kimquy_node::{
  Catalogs, FileInfo, HolderStanding, Node, NodeConfig, NodeProvider, publish_catalog, sync_catalog,
};
use kimquy_store::{Owner, Store};

type TestResult = Result<(), Box<dyn Error>>;

/// What a faulty holder does when it is asked for a shard it says it holds.
#[derive(Clone, Copy)]
enum Fault {
  /// Sends it with one byte changed.
  WrongByte,
  /// Says it has no such shard.
  Withholds,
}

/// Serves what a node would, except for its shards.
struct Liar(NodeProvider, Fault);

impl Provider for Liar {
  fn object(&self, hash: &[u8; 32]) -> io::Result<Option<Vec<u8>>> {
    self.0.object(hash)
  }

  fn shard(&self, id: ShardId) -> io::Result<Option<Vec<u8>>> {
    Ok(match self.1 {
      Fault::WrongByte => self.0.shard(id)?.map(|mut shard| {
        shard[0] ^= 1;
        shard
      }),
      Fault::Withholds => None,
    })
  }

  fn held(&self, content: &[u8; 32], from: u32) -> io::Result<HeldShards> {
    self.0.held(content, from)
  }

  fn head(&self, catalog: &[u8; 32]) -> io::Result<Option<Vec<u8>>> {
    self.0.head(catalog)
  }

  fn merge_head(
    &self,
    catalog: &[u8; 32],
    existing: Option<&[u8]>,
    incoming: &[u8],
  ) -> io::Result<Option<Vec<u8>>> {
    self.0.merge_head(catalog, existing, incoming)
  }
}

fn node_config(seed: &str, catalog: Option<CatalogId>) -> Result<NodeConfig, Box<dyn Error>> {
  let mut text = format!(
    "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\ndht_per_range = 20\nseeds = [\"{seed}\"]\n\n[storage]\nquota = \"1 GiB\"\n"
  );
  if let Some(catalog) = catalog {
    text.push_str(&format!("\n[catalog.\"{catalog}\"]\n"));
  }
  Ok(NodeConfig::parse(&text)?)
}

fn text() -> Vec<u8> {
  "Thương người như thể thương thân.\n"
    .repeat(30_000)
    .into_bytes()
}

/// A publisher with one file of a catalog, [`text`], listing `sources`.
async fn publisher(
  folder: &Path,
  work: &Path,
  coding: CodingParams,
  sources: Vec<SourceRef>,
) -> Result<(Node, CatalogId, kimquy_content::ContentId), Box<dyn Error>> {
  let node = Node::start(
    folder,
    NodeConfig::parse(
      "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\ndht_per_range = 20\n\n[storage]\nquota = \"1 GiB\"\n",
    )?,
  )
  .await?;
  let catalog = node.publisher().create_catalog(
    "Ca dao",
    "takedown@example.org",
    PublisherParams {
      coding: Some(coding),
      create_torrent: Some(false),
      ..PublisherParams::default()
    },
    &work.join("recovery.key"),
  )?;
  let path = work.join("ca-dao.txt");
  fs::write(&path, text())?;
  let content = node.publisher().publish_file(
    catalog,
    &path,
    FileInfo {
      path: "ca-dao.txt".into(),
      title: "Ca dao".into(),
      media_type: None,
      license: License::Spdx("CC0-1.0".into()),
      attribution: None,
      sources,
    },
  )?;
  node.upkeep().await?;
  Ok((node, catalog, content))
}

/// A node that announces itself as a holder of `catalog`, says it holds the
/// whole file `content` of [`publisher`], and has `fault`.
async fn liar(
  key: u8,
  fault: Fault,
  publisher: &Node,
  catalog: CatalogId,
  content: kimquy_content::ContentId,
  original: &Path,
  folder: &Path,
) -> Result<Network, Box<dyn Error>> {
  let catalogs = Catalogs::open(folder)?;
  let store = Arc::new(Store::open(folder)?);
  let layout = publisher.store().layout(content)?.ok_or("no layout")?;
  store.put_layout(&layout)?;
  store.pin_whole_file(Owner(catalog.0), content, original, Path::new("ca-dao.txt"))?;
  let config = NetConfig {
    secret_key: [key; 32],
    address: AddressMode::Public,
    relays: vec![],
    bind: Some(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))),
    pow_nonce: None,
    dht_per_range: 20,
    local_addresses: true,
    seeds: vec![publisher.network().invite()?],
    proxy: None,
    serve: Default::default(),
  };
  let provider = Liar(NodeProvider::new(catalogs.clone(), Some(store)), fault);
  let liar = Network::bind(&config, Arc::new(provider)).await?;
  liar.join(&[], &config.seed_records().await?).await;
  sync_catalog(&liar, &catalogs, catalog).await?;
  publish_catalog(&liar, &catalogs, catalog, 1 << 30, &Location::default()).await?;
  Ok(liar)
}

#[tokio::test(flavor = "multi_thread")]
async fn holders_that_claim_shards_and_send_none_do_not_hold_up_others() -> TestResult {
  let work = tempfile::tempdir()?;
  let publisher_folder = tempfile::tempdir()?;
  // As many shards as holders, so placement gives every holder one.
  let coding = CodingParams::new(2, 8)?;
  let (publisher, catalog, content) =
    publisher(publisher_folder.path(), work.path(), coding, vec![]).await?;
  let mut liars = Vec::new();
  for key in 80..88 {
    let folder = tempfile::tempdir()?;
    let original = work.path().join("ca-dao.txt");
    let fault = Fault::Withholds;
    let network = liar(
      key,
      fault,
      &publisher,
      catalog,
      content,
      &original,
      folder.path(),
    )
    .await?;
    liars.push((network, folder));
  }

  let folder = tempfile::tempdir()?;
  let seed = publisher.network().invite()?;
  let node = Node::start(folder.path(), node_config(&seed, Some(catalog))?).await?;
  let report = node.upkeep().await?;
  let (_, replication) = report.replicated.first().ok_or("nothing replicated")?;
  assert_eq!((replication.fetched, replication.missing), (1, 0));

  node.shutdown().await?;
  for (network, _) in liars {
    network.shutdown().await?;
  }
  publisher.shutdown().await?;
  Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_holder_that_sends_a_wrong_shard_loses_standing() -> TestResult {
  let work = tempfile::tempdir()?;
  let publisher_folder = tempfile::tempdir()?;
  let coding = CodingParams::new(2, 2)?;
  let (publisher, catalog, content) =
    publisher(publisher_folder.path(), work.path(), coding, vec![]).await?;

  // The liar keeps the whole file, announces itself as a holder, and
  // changes every shard it sends.
  let liar_folder = tempfile::tempdir()?;
  let liar = liar(
    77,
    Fault::WrongByte,
    &publisher,
    catalog,
    content,
    &work.path().join("ca-dao.txt"),
    liar_folder.path(),
  )
  .await?;
  let liar_key = liar.public_key();
  let liar_invite = liar.invite()?;
  publisher.shutdown().await?;

  // With the publisher gone, a new holder can fetch its shards only from the liar.
  let folder = tempfile::tempdir()?;
  let node = Node::start(folder.path(), node_config(&liar_invite, Some(catalog))?).await?;
  node.upkeep().await?;
  let status = node.status(catalog).await?;
  let seen = status
    .holders
    .iter()
    .find(|h| h.public_key == liar_key)
    .ok_or("the liar is not listed")?;
  assert_eq!(seen.standing, HolderStanding::Lost);

  node.shutdown().await?;
  liar.shutdown().await?;
  Ok(())
}

/// Serves `body` over HTTP for any range asked, counting the requests.
fn serve(body: Vec<u8>, requests: Arc<AtomicUsize>) -> Result<String, Box<dyn Error>> {
  let listener = TcpListener::bind("127.0.0.1:0")?;
  let address = listener.local_addr()?;
  std::thread::spawn(move || {
    for stream in listener.incoming().flatten() {
      requests.fetch_add(1, Ordering::SeqCst);
      let mut reader = BufReader::new(&stream);
      let mut range = None;
      let mut line = String::new();
      while reader.read_line(&mut line).is_ok_and(|n| n > 0) && line != "\r\n" {
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
          let (a, b) = value.trim().split_once('-').unwrap_or(("0", "0"));
          range = Some((
            a.parse::<usize>().unwrap_or(0),
            b.parse::<usize>().unwrap_or(0) + 1,
          ));
        }
        line.clear();
      }
      let (status, part) = match range {
        Some((a, b)) => ("206 Partial Content", &body[a..b.min(body.len())]),
        None => ("200 OK", &body[..]),
      };
      let mut stream = &stream;
      let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        part.len()
      );
      let _ = stream.write_all(part);
    }
  });
  Ok(format!("http://{address}/archive/ca-dao.txt"))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_source_that_sends_wrong_bytes_is_not_asked_again() -> TestResult {
  let work = tempfile::tempdir()?;
  let requests = Arc::new(AtomicUsize::new(0));
  // The archive serves a file of the right length with other bytes.
  let forged: Vec<u8> = text().iter().map(|b| b ^ 1).collect();
  let url = serve(forged, Arc::clone(&requests))?;
  let publisher_folder = tempfile::tempdir()?;
  let (publisher, catalog, content) = publisher(
    publisher_folder.path(),
    work.path(),
    CodingParams::new(2, 2)?,
    vec![SourceRef {
      scheme: "http".into(),
      id: url,
    }],
  )
  .await?;

  // A reader that keeps nothing syncs the catalog, then loses the only holder.
  let folder = tempfile::tempdir()?;
  let mut config = format!(
    "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\nseeds = [\"{}\"]\n\n[catalog.\"{catalog}\"]\nstorage.quota = 0\n",
    publisher.network().invite()?
  );
  config.push_str("[sources]\nreader_wait = 0\n");
  let reader = Node::start(folder.path(), NodeConfig::parse(&config)?).await?;
  reader.upkeep().await?;
  publisher.shutdown().await?;

  assert!(
    reader
      .read(content, &work.path().join("first.txt"))
      .await
      .is_err()
  );
  let asked = requests.load(Ordering::SeqCst);
  assert!(asked > 0, "the reader asks the source");
  assert!(
    reader
      .read(content, &work.path().join("second.txt"))
      .await
      .is_err()
  );
  assert_eq!(
    requests.load(Ordering::SeqCst),
    asked,
    "a source that sent wrong bytes is skipped for the file"
  );
  reader.shutdown().await?;
  Ok(())
}
