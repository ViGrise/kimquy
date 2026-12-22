//! Catalog behavior that subscribers depend on: who owns a catalog after key
//! changes, which branches count, and what the merged view lists.

mod common;

use std::error::Error;

use common::{content_id, genesis, header, key, record, tombstone};
use kimquy_catalog::tree::{self, MemoryNodes};
use kimquy_catalog::{
  Branch, BranchEdit, BranchRoot, CatalogError, CatalogHead, CatalogId, Header, HeaderChain, KeyId,
  MergedView, PublicKey, PublisherParams, Record, Reset, Revoked, Signer, Successor,
};

type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn a_handoff_moves_ownership_to_the_successor() -> TestResult {
  let genesis = genesis("owner-1", "recovery-1");
  let id = genesis.id()?;
  let mut handoff = header(id, "owner-1", 3, &["owner-1"])?;
  handoff.successor = Some(Successor::sign(&key("owner-2"), id, 3)?);
  let handoff = handoff.sign(&key("owner-1"))?;

  let chain = HeaderChain {
    genesis: genesis.clone(),
    headers: vec![
      header(id, "owner-1", 1, &["owner-1"])?,
      handoff.clone(),
      // Signed by the retired key after the handoff: ignored.
      header(id, "owner-1", 9, &["thief"])?,
    ],
    resets: vec![],
  };
  let verified = chain.verify()?;
  assert_eq!(verified.owner, PublicKey::of(&key("owner-2")).id());
  assert_eq!(verified.header, handoff);

  let mut chain = chain;
  chain.headers.push(header(id, "owner-2", 4, &["owner-2"])?);
  assert_eq!(chain.verify()?.header.seq, 4);

  // A successor that did not accept the handoff does not own the catalog.
  let mut forced = header(id, "owner-1", 3, &["owner-1"])?;
  forced.successor = Some(Successor::sign(&key("owner-2"), id, 2)?);
  let forced = HeaderChain {
    genesis,
    headers: vec![
      header(id, "owner-1", 2, &[])?,
      forced.sign(&key("owner-1"))?,
      header(id, "owner-2", 4, &[])?,
    ],
    resets: vec![],
  };
  assert_eq!(forced.verify()?.owner, PublicKey::of(&key("owner-1")).id());
  Ok(())
}

#[test]
fn the_recovery_key_takes_a_catalog_back_from_a_thief() -> TestResult {
  let genesis = genesis("owner-1", "recovery-1");
  let id = genesis.id()?;
  // The thief holds the owner key from version 6 on: it signs higher
  // versions and hands the catalog to its own key.
  let mut stolen_handoff = header(id, "owner-1", 7, &["thief"])?;
  stolen_handoff.successor = Some(Successor::sign(&key("thief"), id, 7)?);
  let thief_headers = vec![
    header(id, "owner-1", 6, &["thief"])?,
    stolen_handoff.sign(&key("owner-1"))?,
    header(id, "thief", 50, &["thief"])?,
  ];
  // A reset signed by a key the genesis does not name.
  let fake_reset = Reset::sign(
    &key("thief"),
    id,
    1,
    5,
    PublicKey::of(&key("thief")).id(),
    KeyId([0; 32]),
    1_900_000_000,
  )?;
  let mut headers = vec![header(id, "owner-1", 5, &["owner-1"])?];
  headers.extend(thief_headers);
  let mut chain = HeaderChain {
    genesis,
    headers,
    resets: vec![fake_reset],
  };
  assert_eq!(chain.verify()?.owner, PublicKey::of(&key("thief")).id());

  let reset = Reset::sign(
    &key("recovery-1"),
    id,
    1,
    5,
    PublicKey::of(&key("owner-new")).id(),
    PublicKey::of(&key("recovery-2")).id(),
    1_900_000_000,
  )?;
  chain.resets.push(reset);
  chain
    .headers
    .push(header(id, "owner-new", 6, &["owner-new"])?);
  let verified = chain.verify()?;
  assert_eq!(verified.owner, PublicKey::of(&key("owner-new")).id());
  assert_eq!(verified.header.seq, 6);
  assert_eq!(verified.epoch, 1);
  assert_eq!(verified.recovery, PublicKey::of(&key("recovery-2")).id());

  // The old recovery key is spent: it cannot reset the catalog again.
  chain.resets.push(Reset::sign(
    &key("recovery-1"),
    id,
    2,
    6,
    PublicKey::of(&key("thief")).id(),
    KeyId([0; 32]),
    1_900_000_001,
  )?);
  assert_eq!(chain.verify()?.owner, PublicKey::of(&key("owner-new")).id());
  Ok(())
}

#[test]
fn headers_of_another_catalog_do_not_count() -> TestResult {
  let genesis = genesis("owner-1", "recovery-1");
  let other = common::genesis("owner-1", "recovery-other").id()?;
  let chain = HeaderChain {
    genesis,
    headers: vec![header(other, "owner-1", 1, &[])?],
    resets: vec![],
  };
  assert!(matches!(chain.verify(), Err(CatalogError::Chain(_))));
  Ok(())
}

#[test]
fn a_revoked_signer_keeps_only_its_versions_before_revocation() -> TestResult {
  let genesis = genesis("owner", "recovery");
  let id = genesis.id()?;
  let mut revoking = header(id, "owner", 2, &["laptop"])?;
  revoking.revoked = vec![Revoked {
    key: PublicKey::of(&key("stolen-laptop")).id(),
    last_seq: 4,
  }];
  let chain = HeaderChain {
    genesis,
    headers: vec![revoking.sign(&key("owner"))?],
    resets: vec![],
  };
  let verified = chain.verify()?;

  let mut store = MemoryNodes::new();
  let mut branch = Branch::new();
  branch.add(record(1, 100))?;
  let commit = |store: &mut MemoryNodes, signer: &str, seq| {
    branch.commit(store, &key(signer), id, seq, 1_800_000_000 + seq)
  };
  let roots: Vec<BranchRoot> = vec![
    commit(&mut store, "stolen-laptop", 4)?,
    commit(&mut store, "stolen-laptop", 5)?,
    commit(&mut store, "laptop", 1)?,
    commit(&mut store, "laptop", 2)?,
    commit(&mut store, "stranger", 9)?,
  ];
  let mut current: Vec<(KeyId, u64)> = verified
    .current_branches(&roots)
    .iter()
    .map(|r| (r.signer.id(), r.seq))
    .collect();
  current.sort();
  let mut expected = vec![
    (PublicKey::of(&key("stolen-laptop")).id(), 4),
    (PublicKey::of(&key("laptop")).id(), 2),
  ];
  expected.sort();
  assert_eq!(current, expected);
  Ok(())
}

#[test]
fn the_merged_view_picks_the_same_files_on_every_node() -> TestResult {
  let mut laptop = Branch::new();
  let mut server = Branch::new();
  // File 1: both publish; the later record wins.
  laptop.add(record(1, 100))?;
  let mut newer = record(1, 200);
  newer.title = "Book 1, second edition".into();
  server.add(newer.clone())?;
  // File 2: published by the laptop, removed from the server's branch.
  laptop.add(record(2, 100))?;
  server.remove(tombstone(2, 150))?;
  // File 3: removed by mistake, then restored by a newer record.
  laptop.add(record(3, 100))?;
  laptop.remove(tombstone(3, 110))?;
  laptop.add(record(3, 120))?;
  // File 4: a record and a tombstone with the same time; removal wins.
  laptop.add(record(4, 100))?;
  server.remove(tombstone(4, 100))?;

  let laptop_key = PublicKey::of(&key("laptop")).id();
  let server_key = PublicKey::of(&key("server")).id();
  let view = MergedView::new([(laptop_key, &laptop), (server_key, &server)]);
  let reversed = MergedView::new([(server_key, &server), (laptop_key, &laptop)]);
  assert_eq!(view, reversed);

  assert_eq!(view.get(&content_id(1).0).map(|v| &v.entry), Some(&newer));
  assert!(view.get(&content_id(2).0).is_none());
  assert_eq!(view.get(&content_id(3).0).map(|v| v.entry.time), Some(120));
  assert!(view.get(&content_id(4).0).is_none());
  assert_eq!(view.len(), 2);
  Ok(())
}

#[test]
fn a_branch_refuses_changes_out_of_time_order() -> TestResult {
  let mut branch = Branch::new();
  branch.add(record(1, 100))?;
  assert!(matches!(
    branch.add(record(1, 100)),
    Err(CatalogError::Conflict(_))
  ));
  assert!(matches!(
    branch.remove(tombstone(1, 90)),
    Err(CatalogError::Conflict(_))
  ));
  branch.remove(tombstone(1, 110))?;
  assert!(matches!(
    branch.add(record(1, 105)),
    Err(CatalogError::Conflict(_))
  ));
  Ok(())
}

#[test]
fn an_edit_signs_the_same_trees_as_the_whole_branch() -> TestResult {
  let id = genesis("owner", "recovery").id()?;
  let mut nodes = MemoryNodes::new();
  let mut branch = Branch::new();
  for n in 0..300 {
    branch.add(record(n, 100))?;
  }
  branch.remove(tombstone(7, 150))?;
  let first = branch.commit(&mut nodes, &key("owner"), id, 1, 1_800_000_000)?;

  let mut edit = BranchEdit::new(&mut nodes, Some(&first))?;
  for (record, tombstone) in [
    (Some(record(7, 200)), None),
    (Some(record(500, 200)), None),
    (None, Some(tombstone(20, 200))),
    (None, Some(tombstone(900, 200))),
  ] {
    if let Some(record) = record {
      branch.add(record.clone())?;
      edit.add(record)?;
    }
    if let Some(tombstone) = tombstone {
      branch.remove(tombstone.clone())?;
      edit.remove(tombstone)?;
    }
  }
  // The rules on times hold against the stored version and the edit alike.
  for time in [150, 200] {
    assert!(matches!(
      edit.add(record(20, time)),
      Err(CatalogError::Conflict(_))
    ));
    assert!(matches!(
      edit.remove(tombstone(7, time)),
      Err(CatalogError::Conflict(_))
    ));
  }
  let second = edit.commit(&key("owner"), id, 2, 1_800_000_100)?;
  assert_eq!(Branch::load(&nodes, &second)?, branch);
  let whole = branch.commit(&mut MemoryNodes::new(), &key("owner"), id, 2, 1_800_000_100)?;
  assert_eq!(
    (second.records, second.tombstones),
    (whole.records, whole.tombstones)
  );
  Ok(())
}

#[test]
fn a_synced_branch_reads_back_as_published() -> TestResult {
  let genesis = genesis("owner", "recovery");
  let id = genesis.id()?;
  let mut publisher = MemoryNodes::new();
  let mut branch = Branch::new();
  for n in 0..200 {
    branch.add(record(n, 100))?;
  }
  branch.remove(tombstone(7, 150))?;
  let root = branch.commit(&mut publisher, &key("owner"), id, 1, 1_800_000_000)?;
  let root = BranchRoot::decode(&root.encode()?)?;
  root.verify_signature()?;

  let mut subscriber = MemoryNodes::new();
  tree::fetch(&root.records, &mut subscriber, &publisher)?;
  tree::fetch(&root.tombstones, &mut subscriber, &publisher)?;
  assert_eq!(Branch::load(&subscriber, &root)?, branch);
  Ok(())
}

#[test]
fn records_must_stay_inside_the_mount_and_carry_a_title() -> TestResult {
  for path in ["../etc/passwd", "/abs", "a//b", "a/./b", ""] {
    let mut bad = record(1, 100);
    bad.path = path.into();
    assert!(bad.encode().is_err(), "{path:?}");
  }
  let mut untitled = record(1, 100);
  untitled.title = " ".into();
  assert!(untitled.encode().is_err());
  Ok(())
}

#[test]
fn a_blocklist_feed_blocks_until_a_tombstone_lifts_the_block() -> TestResult {
  let block = |n: u32, time| kimquy_catalog::BlockEntry {
    content_id: content_id(n),
    reason: kimquy_catalog::RemovalReason::Copyright,
    note: None,
    license: kimquy_catalog::License::Spdx("CC0-1.0".into()),
    time,
    extensions: Vec::new(),
  };
  let mut editor = Branch::new();
  editor.add(block(1, 100))?;
  editor.add(block(2, 100))?;
  let mut reviewer = Branch::new();
  reviewer.remove(tombstone(2, 150))?;

  let feed = MergedView::new([
    (PublicKey::of(&key("editor")).id(), &editor),
    (PublicKey::of(&key("reviewer")).id(), &reviewer),
  ]);
  assert!(feed.get(&content_id(1).0).is_some());
  assert!(feed.get(&content_id(2).0).is_none());
  Ok(())
}

#[test]
fn heads_from_different_peers_merge_to_what_counts() -> TestResult {
  let genesis = genesis("owner", "recovery");
  let id = genesis.id()?;
  let mut store = MemoryNodes::new();
  let mut branch = Branch::new();
  branch.add(record(1, 100))?;
  let laptop_v1 = branch.commit(&mut store, &key("laptop"), id, 1, 1_800_000_001)?;
  let laptop_v2 = branch.commit(&mut store, &key("laptop"), id, 2, 1_800_000_002)?;
  let server_v1 = branch.commit(&mut store, &key("server"), id, 1, 1_800_000_003)?;
  let stranger = branch.commit(&mut store, &key("stranger"), id, 9, 1_800_000_004)?;

  let old = HeaderChain {
    genesis: genesis.clone(),
    headers: vec![header(id, "owner", 1, &["laptop"])?],
    resets: vec![],
  };
  let new = HeaderChain {
    genesis: genesis.clone(),
    headers: vec![header(id, "owner", 2, &["laptop", "server"])?],
    resets: vec![],
  };
  let a = CatalogHead::new(&old.verify()?, genesis.clone(), [&laptop_v2, &stranger]);
  let b = CatalogHead::new(&new.verify()?, genesis.clone(), [&laptop_v1, &server_v1]);
  let ab = a.merge(&b)?;
  let ba = b.merge(&a)?;
  assert_eq!(ab.encode()?, ba.encode()?);
  assert_eq!(CatalogHead::decode(&ab.encode()?)?, ab);

  let (verified, roots) = ab.verify()?;
  assert_eq!(verified.header.seq, 2);
  let mut current: Vec<(KeyId, u64)> = roots.iter().map(|r| (r.signer.id(), r.seq)).collect();
  current.sort();
  let mut expected = vec![
    (PublicKey::of(&key("laptop")).id(), 2),
    (PublicKey::of(&key("server")).id(), 1),
  ];
  expected.sort();
  assert_eq!(current, expected);
  assert_eq!(ab.headers.len(), 1, "superseded headers are dropped");
  Ok(())
}

#[test]
fn a_source_entry_takes_no_extension_keys() -> TestResult {
  use ciborium::Value;
  use kimquy_catalog::Record;
  let mut record = record(1, 100);
  record.sources = vec![kimquy_catalog::SourceRef {
    scheme: "http".into(),
    id: "https://example.org/1".into(),
  }];
  let bytes = record.encode()?;
  assert_eq!(Record::decode(&bytes)?, record);
  let Value::Map(mut entries) = ciborium::from_reader::<Value, _>(&bytes[..])? else {
    return Err("a record is a map".into());
  };
  for (key, value) in &mut entries {
    if key == &Value::Text("sources".into())
      && let Value::Array(sources) = value
      && let Some(Value::Map(source)) = sources.first_mut()
    {
      source.push((Value::Text("x-mirror".into()), Value::Bool(true)));
    }
  }
  let extended = kimquy_content::cbor::canonical_bytes(Value::Map(entries))?;
  assert!(Record::decode(&extended).is_err());
  Ok(())
}

#[test]
fn a_record_threshold_may_fit_any_coding_and_a_header_threshold_its_own() -> TestResult {
  let threshold = |value| PublisherParams {
    healing_threshold: Some(value),
    ..PublisherParams::default()
  };
  let mut small = record(1, 100);
  small.replication = threshold(6);
  assert_eq!(Record::decode(&small.encode()?)?, small);
  small.replication = threshold(1);
  assert!(small.encode().is_err());

  // A header without coding parameters means 10 + 30 shards.
  let mut header = Header::new(CatalogId([1; 32]), 1, 100, "Books", "takedown@example.org");
  header.defaults = threshold(6);
  assert!(header.sign(&key("owner")).is_err());
  Ok(())
}

#[test]
fn a_head_holds_a_branch_of_every_signer_and_revoked_signer() -> TestResult {
  let genesis = genesis("owner", "recovery");
  let id = genesis.id()?;
  let name = |n: usize| format!("signer-{n}");
  let mut full = Header::new(id, 1, 100, &"n".repeat(256), &"c".repeat(512));
  full.description = Some("d".repeat(16 * 1024));
  full.signers = (0..64)
    .map(|n| Signer {
      key: PublicKey::of(&key(&name(n))).id(),
      label: "l".repeat(256),
    })
    .collect();
  full.revoked = (64..128)
    .map(|n| Revoked {
      key: PublicKey::of(&key(&name(n))).id(),
      last_seq: 1,
    })
    .collect();
  let chain = HeaderChain {
    genesis: genesis.clone(),
    headers: vec![full.clone().sign(&key("owner"))?],
    resets: vec![],
  };
  let mut store = MemoryNodes::new();
  let roots = (0..128)
    .map(|n| Branch::<Record>::new().commit(&mut store, &key(&name(n)), id, 1, 100))
    .collect::<Result<Vec<_>, _>>()?;
  let head = CatalogHead::new(&chain.verify()?, genesis, &roots);
  assert_eq!(head.roots.len(), 128);
  assert_eq!(CatalogHead::decode(&head.encode()?)?, head);

  full.signers.push(Signer {
    key: PublicKey::of(&key("one-more")).id(),
    label: "laptop".into(),
  });
  assert!(full.sign(&key("owner")).and_then(|h| h.encode()).is_err());
  Ok(())
}
