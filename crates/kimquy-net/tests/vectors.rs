//! Wire test vectors for fetch requests and DHT messages. A failure means the wire format
//! changed, which needs a new ALPN version.

use std::error::Error;
use std::fs;
use std::path::PathBuf;

use kimquy_content::ContentId;
use kimquy_erasure::{CodingParams, HeldShards, ShardId};
use kimquy_net::audit::{Answer, Challenge};
use kimquy_net::dht::{
  AddressRecord, DhtRequest, DhtResponse, HolderRecord, NodeId, Query, ValueKind, find_pow,
};
use kimquy_net::profile::{self, Profile};
use kimquy_net::ratings::{self, Ratings};
use kimquy_net::work::{Offer, WorkMessage};
use kimquy_net::{Request, decode_held, encode_held};
use serde_json::{Value, json};

fn hex(bytes: &[u8]) -> String {
  bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn fetch_request_vectors_match() -> Result<(), Box<dyn Error>> {
  let requests = [
    ("object", Request::Object([0x11; 32], 3 << 20)),
    (
      "shard",
      Request::Shard(ShardId {
        content_id: ContentId([0x22; 32]),
        group: 70_000,
        index: 39,
      }),
    ),
    ("head", Request::Head([0x33; 32])),
    ("held", Request::Held([0x44; 32], 70_000)),
  ];
  let mut actual = serde_json::Map::new();
  for (name, request) in requests {
    let bytes = request.encode()?;
    assert_eq!(Request::decode(&bytes)?, request);
    actual.insert(name.into(), Value::String(hex(&bytes)));
  }
  // A whole file of three groups coded 4+4, and part of a longer one.
  let whole = HeldShards::whole(0, 3, CodingParams::new(4, 4)?);
  let mut part = HeldShards::from_sorted([(5, 0), (5, 39), (6, 0), (6, 39), (9, 12)]);
  part.cut(70_000);
  for (name, held) in [("held_whole", whole), ("held_part", part)] {
    let bytes = encode_held(held.clone())?;
    assert_eq!(decode_held(&bytes, 0)?, held);
    actual.insert(name.into(), Value::String(hex(&bytes)));
  }
  let actual = json!(actual);
  let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/fetch-v2.json");
  let expected: Value = serde_json::from_str(&fs::read_to_string(path)?)?;
  assert_eq!(
    actual,
    expected,
    "actual vectors:\n{}",
    serde_json::to_string_pretty(&actual)?
  );
  Ok(())
}

#[test]
fn dht_vectors_match() -> Result<(), Box<dyn Error>> {
  let secret = iroh::SecretKey::from_bytes(&[0x44; 32]);
  let nonce = find_pow(secret.public().as_bytes());
  let address = AddressRecord::sign(
    &secret,
    nonce,
    Some("https://relay.example.org./".into()),
    vec!["192.0.2.7:4433".parse()?],
    1_800_000_000,
  )?;
  let holder = HolderRecord::sign(
    &secret,
    nonce,
    [0x55; 32],
    1 << 40,
    Some("VN".into()),
    Some("AS64500".into()),
    1_800_000_000,
  )?;
  let find_value = DhtRequest {
    from: Some(address.clone()),
    query: Query::FindValue(ValueKind::Holder, [0x55; 32]),
  };
  let find_node = DhtRequest {
    from: None,
    query: Query::FindNode(NodeId([0x66; 32])),
  };
  let answer = DhtResponse {
    from: Some(address.clone()),
    nodes: vec![address.clone()],
    values: vec![holder.encode()?],
    stored: false,
  };
  assert_eq!(DhtRequest::decode(&find_value.encode()?)?, find_value);
  assert_eq!(DhtResponse::decode(&answer.encode()?)?, answer);

  let actual = json!({
    "pow_nonce": nonce,
    "address_record": hex(&address.encode()?),
    "holder_record": hex(&holder.encode()?),
    "find_value": hex(&find_value.encode()?),
    "find_node": hex(&find_node.encode()?),
    "answer": hex(&answer.encode()?),
  });
  let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/dht-v1.json");
  let expected: Value = serde_json::from_str(&fs::read_to_string(path)?)?;
  assert_eq!(
    actual,
    expected,
    "actual vectors:\n{}",
    serde_json::to_string_pretty(&actual)?
  );
  Ok(())
}

#[test]
fn audit_vectors_match() -> Result<(), Box<dyn Error>> {
  let shard: Vec<u8> = (0..3000u32).map(|n| (n % 251) as u8).collect();
  let challenge = Challenge {
    shard: ShardId {
      content_id: ContentId([0x66; 32]),
      group: 3,
      index: 17,
    },
    chunks: vec![0, 2],
    nonce: [0x77; 16],
  };
  let answer = Answer {
    nonce: challenge.nonce,
    proofs: kimquy_content::proof::prove_chunks(&shard, &challenge.chunks).ok_or("proofs")?,
  };
  let challenge_bytes = challenge.encode()?;
  let answer_bytes = answer.encode()?;
  assert_eq!(Challenge::decode(&challenge_bytes)?, challenge);
  assert_eq!(Answer::decode(&answer_bytes)?, answer);
  let actual = json!({
    "shard": hex(&shard),
    "shard_hash": hex(blake3::hash(&shard).as_bytes()),
    "challenge": hex(&challenge_bytes),
    "answer": hex(&answer_bytes),
  });
  let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/audit-v1.json");
  let expected: Value = serde_json::from_str(&fs::read_to_string(path)?)?;
  assert_eq!(
    actual,
    expected,
    "actual vectors:\n{}",
    serde_json::to_string_pretty(&actual)?
  );
  Ok(())
}

#[test]
fn work_vectors_match() -> Result<(), Box<dyn Error>> {
  let reader = [0x66; 32];
  let offer = Offer {
    challenge: [0x77; 32],
    minute: 30_000_000,
    bits: 12,
  };
  let nonce = offer.solve(&reader).ok_or("no solution")?;
  let proof = WorkMessage::Proof(offer.clone(), nonce);
  assert_eq!(Offer::decode(&offer.encode()?)?, offer);
  assert_eq!(WorkMessage::decode(&proof.encode()?)?, proof);
  let actual = json!({
    "reader": hex(&reader),
    "ask": hex(&WorkMessage::Ask.encode()?),
    "offer": hex(&offer.encode()?),
    "nonce": nonce,
    "proof": hex(&proof.encode()?),
  });
  let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/work-v1.json");
  let expected: Value = serde_json::from_str(&fs::read_to_string(path)?)?;
  assert_eq!(
    actual,
    expected,
    "actual vectors:\n{}",
    serde_json::to_string_pretty(&actual)?
  );
  Ok(())
}

#[test]
fn ratings_vectors_match() -> Result<(), Box<dyn Error>> {
  let secret = iroh::SecretKey::from_bytes(&[0x44; 32]);
  let time = 1_800_000_000;
  let holders = [([0x99; 32], time - 604_800), ([0x88; 32], time)];
  let signed = Ratings::sign(&secret, holders.into(), time)?;
  let bytes = signed.encode()?;
  assert_eq!(Ratings::decode(&bytes)?, signed);
  // A changed time, holder or signature is refused.
  for at in [bytes.len() / 4, bytes.len() / 2, bytes.len() - 1] {
    let mut changed = bytes.clone();
    changed[at] ^= 1;
    assert!(Ratings::decode(&changed).is_err(), "byte {at}");
  }
  let actual = json!({
    "request": hex(&ratings::encode_request()?),
    "ratings": hex(&bytes),
  });
  let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/ratings-v1.json");
  let expected: Value = serde_json::from_str(&fs::read_to_string(path)?)?;
  assert_eq!(
    actual,
    expected,
    "actual vectors:\n{}",
    serde_json::to_string_pretty(&actual)?
  );
  Ok(())
}

#[test]
fn profile_vectors_match() -> Result<(), Box<dyn Error>> {
  let profile = Profile {
    name: "Thư viện Đà Nẵng".into(),
  };
  let encoded = profile.encode()?;
  assert_eq!(Profile::decode(&encoded)?, profile);
  let actual = json!({
    "name": profile.name,
    "request": hex(&profile::encode_request()?),
    "profile": hex(&encoded),
  });
  let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/profile-v1.json");
  let expected: Value = serde_json::from_str(&fs::read_to_string(path)?)?;
  assert_eq!(
    actual,
    expected,
    "actual vectors:\n{}",
    serde_json::to_string_pretty(&actual)?
  );
  Ok(())
}
