//! Writes small IPv4 IP data files in the MaxMind DB format, in the shape
//! of DB-IP's IP to Country Lite and IP to ASN Lite files.

use std::net::Ipv4Addr;

/// A value in the data section.
pub enum Data {
  Text(String),
  U16(u16),
  U32(u32),
  U64(u64),
  Double(f64),
  Map(Vec<(String, Data)>),
  Array(Vec<Data>),
}

fn control(out: &mut Vec<u8>, kind: u8, size: usize) {
  assert!(size < 29, "only short values are written");
  if kind <= 7 {
    out.push((kind << 5) | size as u8);
  } else {
    out.push(size as u8);
    out.push(kind - 7);
  }
}

fn uint(out: &mut Vec<u8>, kind: u8, value: u64) {
  let bytes = value.to_be_bytes();
  let skip = bytes.iter().take_while(|b| **b == 0).count();
  control(out, kind, bytes.len() - skip);
  out.extend_from_slice(&bytes[skip..]);
}

fn encode(out: &mut Vec<u8>, data: &Data) {
  match data {
    Data::Text(text) => {
      control(out, 2, text.len());
      out.extend_from_slice(text.as_bytes());
    }
    Data::U16(n) => uint(out, 5, u64::from(*n)),
    Data::U32(n) => uint(out, 6, u64::from(*n)),
    Data::U64(n) => uint(out, 9, *n),
    Data::Double(n) => {
      control(out, 3, 8);
      out.extend_from_slice(&n.to_be_bytes());
    }
    Data::Map(entries) => {
      control(out, 7, entries.len());
      for (key, value) in entries {
        encode(out, &Data::Text(key.clone()));
        encode(out, value);
      }
    }
    Data::Array(items) => {
      control(out, 11, items.len());
      for item in items {
        encode(out, item);
      }
    }
  }
}

#[derive(Clone, Copy)]
enum Link {
  Empty,
  Node(usize),
  Data(usize),
}

/// A database that maps each `(network, prefix length)` to its data.
pub fn database(kind: &str, networks: &[(Ipv4Addr, u8, Data)]) -> Vec<u8> {
  let mut data = Vec::new();
  let mut nodes = vec![[Link::Empty; 2]];
  for (address, prefix, value) in networks {
    let offset = data.len();
    encode(&mut data, value);
    let bits = u32::from(*address);
    let mut node = 0;
    for depth in 0..*prefix {
      let side = ((bits >> (31 - depth)) & 1) as usize;
      if depth + 1 == *prefix {
        nodes[node][side] = Link::Data(offset);
      } else {
        node = match nodes[node][side] {
          Link::Node(next) => next,
          _ => {
            nodes.push([Link::Empty; 2]);
            let next = nodes.len() - 1;
            nodes[node][side] = Link::Node(next);
            next
          }
        };
      }
    }
  }
  let count = nodes.len();
  let mut out = Vec::new();
  for node in &nodes {
    for link in node {
      let value = match *link {
        Link::Empty => count,
        Link::Node(next) => next,
        Link::Data(offset) => count + 16 + offset,
      };
      out.extend_from_slice(&(value as u32).to_be_bytes()[1..]);
    }
  }
  out.extend_from_slice(&[0; 16]);
  out.extend_from_slice(&data);
  out.extend_from_slice(b"\xAB\xCD\xEFMaxMind.com");
  let text = |s: &str| Data::Text(s.into());
  encode(
    &mut out,
    &Data::Map(vec![
      ("binary_format_major_version".into(), Data::U16(2)),
      ("binary_format_minor_version".into(), Data::U16(0)),
      ("build_epoch".into(), Data::U64(1_700_000_000)),
      ("database_type".into(), text(kind)),
      ("description".into(), Data::Map(vec![])),
      ("ip_version".into(), Data::U16(4)),
      ("languages".into(), Data::Array(vec![])),
      ("node_count".into(), Data::U32(count as u32)),
      ("record_size".into(), Data::U16(24)),
    ]),
  );
  out
}

/// A country file entry.
pub fn country(code: &str) -> Data {
  Data::Map(vec![(
    "country".into(),
    Data::Map(vec![("iso_code".into(), Data::Text(code.into()))]),
  )])
}

/// A city file entry.
pub fn city(name: &str, latitude: f64, longitude: f64) -> Data {
  let map = |entries: Vec<(&str, Data)>| {
    let entries = entries.into_iter().map(|(key, value)| (key.into(), value));
    Data::Map(entries.collect())
  };
  let names = map(vec![("en", Data::Text(name.into()))]);
  map(vec![
    ("city", map(vec![("names", names)])),
    (
      "location",
      map(vec![
        ("latitude", Data::Double(latitude)),
        ("longitude", Data::Double(longitude)),
      ]),
    ),
  ])
}

/// A network (ASN) file entry.
pub fn asn(number: u32) -> Data {
  Data::Map(vec![("autonomous_system_number".into(), Data::U32(number))])
}
