//! A node counts a holder that passes its own audits as established on the
//! signed word of a node its operator trusts, and keeps what it knows of
//! holders across a restart. A node that only reads shares no ratings.

use std::error::Error;
use std::fs;

use kimquy_catalog::{CatalogId, License, PublisherParams};
use kimquy_erasure::CodingParams;
use kimquy_node::{FileInfo, HolderStanding, Node, NodeConfig};
use kimquy_replicate::standing::Standing;

type TestResult = Result<(), Box<dyn Error>>;

const DAY: u64 = 24 * 60 * 60;

fn hex(key: [u8; 32]) -> String {
  key.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn established(needs: &[kimquy_node::Need], catalog: CatalogId) -> Option<(u32, u32)> {
  let need = needs.iter().find(|need| need.catalog == catalog)?;
  Some((need.holders, need.established))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_word_of_a_trusted_node_counts_for_a_holder_that_passes_here_too() -> TestResult {
  let work = tempfile::tempdir()?;
  let (library_store, holder_store, newcomer_store) = (
    tempfile::tempdir()?,
    tempfile::tempdir()?,
    tempfile::tempdir()?,
  );
  let bare = "[network]\npublic_network = false\nbind = \"127.0.0.1:0\"\n";

  // The library has audited the holder for ten days.
  let holder = Node::start(holder_store.path(), NodeConfig::parse(bare)?).await?;
  let holder_key = holder.network().public_key();
  holder.shutdown().await?;
  let now = std::time::SystemTime::now()
    .duration_since(std::time::UNIX_EPOCH)?
    .as_secs();
  let mut audited = Standing::default();
  audited.record(holder_key, true, now - 10 * DAY);
  fs::write(library_store.path().join("standing"), audited.encode(now))?;
  let library = Node::start(
    library_store.path(),
    NodeConfig::parse(&format!("{bare}\n[storage]\nquota = \"1 GiB\"\n"))?,
  )
  .await?;
  let library_key = library.network().public_key();
  let catalog = library.publisher().create_catalog(
    "Ca dao",
    "takedown@example.org",
    PublisherParams {
      coding: Some(CodingParams::new(2, 2)?),
      ..PublisherParams::default()
    },
    &work.path().join("recovery.key"),
  )?;
  let path = work.path().join("ca-dao.txt");
  fs::write(&path, "Công cha như núi Thái Sơn.\n".repeat(10_000))?;
  library.publisher().publish_file(
    catalog,
    &path,
    FileInfo {
      path: "ca-dao.txt".into(),
      title: "Ca dao".into(),
      media_type: None,
      license: License::Spdx("CC0-1.0".into()),
      attribution: None,
      sources: vec![],
    },
  )?;
  library.upkeep().await?;

  let follow = |extra: &str| -> Result<NodeConfig, Box<dyn Error>> {
    Ok(NodeConfig::parse(&format!(
      "{bare}seeds = [\"{}\"]\n\n{extra}\n\n[catalog.\"{catalog}\"]\nstorage.quota = \"1 GiB\"\n",
      library.network().invite()?
    ))?)
  };
  let holder = Node::start(holder_store.path(), follow("[reputation]\nshare = false")?).await?;
  holder.upkeep().await?;
  library.upkeep().await?;

  let trusting = format!("[reputation]\ntrusted = [\"{}\"]", hex(library_key));
  let newcomer = Node::start(newcomer_store.path(), follow(&trusting)?).await?;
  newcomer.upkeep().await?;
  newcomer.upkeep().await?;
  // The library and the newcomer itself are new to the newcomer, whatever
  // the library says of itself.
  assert_eq!(
    established(&newcomer.needs().await?, catalog),
    Some((3, 1)),
    "the holder alone is established"
  );
  assert_eq!(newcomer.network().ratings_of(&holder_key).await?, None);

  // A node that only reads audits holders too, and tells nobody which: the
  // list would show what it reads.
  let reader_store = tempfile::tempdir()?;
  let reading = format!(
    "{bare}seeds = [\"{}\"]\n\n[catalog.\"{catalog}\"]\nstorage.quota = 0\n",
    library.network().invite()?
  );
  let reader = Node::start(reader_store.path(), NodeConfig::parse(&reading)?).await?;
  let round = reader.upkeep().await?;
  assert!(round.audits.iter().any(|(_, audits)| audits.passed > 0));
  let reader_key = reader.network().public_key();
  assert_eq!(library.network().ratings_of(&reader_key).await?, None);
  let said = reader.network().ratings_of(&library_key).await?;
  assert!(said.is_some_and(|ratings| ratings.since(&holder_key).is_some()));
  reader.shutdown().await?;

  // A restart forgets neither its own audits nor the library's word.
  newcomer.shutdown().await?;
  library.shutdown().await?;
  let newcomer = Node::start(
    newcomer_store.path(),
    NodeConfig::parse(&format!(
      "{bare}seeds = [\"{}\"]\n\n{trusting}\n\n[catalog.\"{catalog}\"]\nstorage.quota = \"1 GiB\"\n",
      holder.network().invite()?
    ))?,
  )
  .await?;
  let status = newcomer.status(catalog).await?;
  let seen = status
    .holders
    .iter()
    .find(|h| h.public_key == holder_key)
    .ok_or("the holder is not listed")?;
  assert_eq!(seen.standing, HolderStanding::Proven);
  assert!(
    seen
      .trusted_since
      .is_some_and(|since| since <= now - 9 * DAY)
  );

  assert!(NodeConfig::parse("[reputation]\ntrusted = [\"library\"]\n").is_err());
  newcomer.shutdown().await?;
  holder.shutdown().await?;
  Ok(())
}
