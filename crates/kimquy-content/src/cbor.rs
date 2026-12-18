//! Deterministic CBOR, the encoding of every Kimquy record that is hashed or signed.
//!
//! Records use the core deterministic encoding of RFC 8949: shortest
//! integers, definite lengths, and map keys sorted by their encoded bytes, so
//! the same record always gives the same bytes and the same hash. Map keys
//! are text. Keys starting with `x-` are extensions: [`Fields::finish`] returns
//! them so a decoder keeps them and writes them back.

use ciborium::Value;
use ciborium::value::Integer;

use crate::HASH_LEN;

/// A record is not valid deterministic CBOR of the expected shape.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct CborError(pub String);

impl CborError {
  fn new(message: impl Into<String>) -> Self {
    Self(message.into())
  }
}

/// Encodes `value` with every map's keys sorted by their encoded bytes.
/// Fails on a duplicate map key.
pub fn canonical_bytes(value: Value) -> Result<Vec<u8>, CborError> {
  let mut out = Vec::new();
  ciborium::into_writer(&sort_maps(value)?, &mut out).map_err(|e| CborError::new(e.to_string()))?;
  Ok(out)
}

/// Decodes `bytes` and checks that they are the deterministic encoding of
/// the value they hold, so a record has exactly one valid encoding and one hash.
pub fn decode_canonical(bytes: &[u8]) -> Result<Value, CborError> {
  let value: Value = ciborium::from_reader(bytes).map_err(|e| CborError::new(e.to_string()))?;
  if canonical_bytes(value.clone())? != bytes {
    return Err(CborError::new("not in deterministic encoding"));
  }
  Ok(value)
}

fn sort_maps(value: Value) -> Result<Value, CborError> {
  Ok(match value {
    Value::Map(entries) => {
      let mut keyed = Vec::with_capacity(entries.len());
      for (k, v) in entries {
        let mut key_bytes = Vec::new();
        ciborium::into_writer(&k, &mut key_bytes).map_err(|e| CborError::new(e.to_string()))?;
        keyed.push((key_bytes, k, sort_maps(v)?));
      }
      keyed.sort_by(|a, b| a.0.cmp(&b.0));
      if keyed.windows(2).any(|w| w[0].0 == w[1].0) {
        return Err(CborError::new("duplicate map key"));
      }
      Value::Map(keyed.into_iter().map(|(_, k, v)| (k, v)).collect())
    }
    Value::Array(items) => {
      Value::Array(items.into_iter().map(sort_maps).collect::<Result<_, _>>()?)
    }
    other => other,
  })
}

/// Builds the entries of a map to encode.
#[derive(Debug, Default)]
pub struct MapBuilder(Vec<(Value, Value)>);

impl MapBuilder {
  /// An empty map.
  pub fn new() -> Self {
    Self::default()
  }

  /// Adds `key` with any value.
  pub fn value(mut self, key: &str, value: Value) -> Self {
    self.0.push((Value::Text(key.into()), value));
    self
  }

  /// Adds `key` with an unsigned integer.
  pub fn uint(self, key: &str, value: u64) -> Self {
    self.value(key, Value::Integer(Integer::from(value)))
  }

  /// Adds `key` with a signed integer.
  pub fn int(self, key: &str, value: i64) -> Self {
    self.value(key, Value::Integer(Integer::from(value)))
  }

  /// Adds `key` with text.
  pub fn text(self, key: &str, value: &str) -> Self {
    self.value(key, Value::Text(value.into()))
  }

  /// Adds `key` with a byte string.
  pub fn bytes(self, key: &str, value: &[u8]) -> Self {
    self.value(key, Value::Bytes(value.to_vec()))
  }

  /// Adds `key` with a boolean.
  pub fn bool(self, key: &str, value: bool) -> Self {
    self.value(key, Value::Bool(value))
  }

  /// Adds `key` only when `value` is present.
  pub fn opt(self, key: &str, value: Option<Value>) -> Self {
    match value {
      Some(v) => self.value(key, v),
      None => self,
    }
  }

  /// Adds extension entries kept from a decoded map.
  pub fn extensions(mut self, extensions: &[(String, Value)]) -> Self {
    self.0.extend(
      extensions
        .iter()
        .map(|(k, v)| (Value::Text(k.clone()), v.clone())),
    );
    self
  }

  /// The finished map.
  pub fn build(self) -> Value {
    Value::Map(self.0)
  }
}

/// The entries of a decoded map, taken one by one.
#[derive(Debug)]
pub struct Fields(Vec<(String, Value)>);

impl Fields {
  /// Takes the entries of `value`, which must be a map with text keys.
  pub fn new(value: Value) -> Result<Self, CborError> {
    let Value::Map(entries) = value else {
      return Err(CborError::new("expected a map"));
    };
    let mut fields = Vec::with_capacity(entries.len());
    for (k, v) in entries {
      let Value::Text(k) = k else {
        return Err(CborError::new("map keys must be text"));
      };
      fields.push((k, v));
    }
    Ok(Self(fields))
  }

  /// Removes and returns `key`, if present.
  pub fn take_opt(&mut self, key: &str) -> Option<Value> {
    let pos = self.0.iter().position(|(k, _)| k == key)?;
    Some(self.0.remove(pos).1)
  }

  /// Removes and returns `key`.
  pub fn take(&mut self, key: &str) -> Result<Value, CborError> {
    self
      .take_opt(key)
      .ok_or_else(|| CborError::new(format!("missing field {key}")))
  }

  /// Removes `key` and reads it as an unsigned integer.
  pub fn uint(&mut self, key: &str) -> Result<u64, CborError> {
    as_uint(self.take(key)?, key)
  }

  /// Removes `key`, if present, and reads it as an unsigned integer.
  pub fn uint_opt(&mut self, key: &str) -> Result<Option<u64>, CborError> {
    self.take_opt(key).map(|v| as_uint(v, key)).transpose()
  }

  /// Removes `key` and reads it as a signed integer.
  pub fn int(&mut self, key: &str) -> Result<i64, CborError> {
    match self.take(key)? {
      Value::Integer(i) => i64::try_from(i).map_err(|e| CborError::new(format!("{key}: {e}"))),
      _ => Err(CborError::new(format!("{key} must be an integer"))),
    }
  }

  /// Removes `key` and reads it as text.
  pub fn text(&mut self, key: &str) -> Result<String, CborError> {
    as_text(self.take(key)?, key)
  }

  /// Removes `key`, if present, and reads it as text.
  pub fn text_opt(&mut self, key: &str) -> Result<Option<String>, CborError> {
    self.take_opt(key).map(|v| as_text(v, key)).transpose()
  }

  /// Removes `key` and reads it as a byte string.
  pub fn bytes(&mut self, key: &str) -> Result<Vec<u8>, CborError> {
    as_bytes(self.take(key)?, key)
  }

  /// Removes `key` and reads it as a boolean.
  pub fn bool_opt(&mut self, key: &str) -> Result<Option<bool>, CborError> {
    match self.take_opt(key) {
      None => Ok(None),
      Some(Value::Bool(b)) => Ok(Some(b)),
      Some(_) => Err(CborError::new(format!("{key} must be a boolean"))),
    }
  }

  /// Removes `key` and reads it as a BLAKE3 hash.
  pub fn hash(&mut self, key: &str) -> Result<[u8; HASH_LEN], CborError> {
    as_hash(self.take(key)?, key)
  }

  /// Removes `key`, if present, and reads it as a BLAKE3 hash.
  pub fn hash_opt(&mut self, key: &str) -> Result<Option<[u8; HASH_LEN]>, CborError> {
    self.take_opt(key).map(|v| as_hash(v, key)).transpose()
  }

  /// Removes `key` and reads it as an array.
  pub fn array(&mut self, key: &str) -> Result<Vec<Value>, CborError> {
    as_array(self.take(key)?, key)
  }

  /// Removes `key`, if present, and reads it as an array.
  pub fn array_opt(&mut self, key: &str) -> Result<Option<Vec<Value>>, CborError> {
    self.take_opt(key).map(|v| as_array(v, key)).transpose()
  }

  /// Returns every remaining entry, for a map whose keys are data.
  pub fn into_entries(self) -> Vec<(String, Value)> {
    self.0
  }

  /// Returns the remaining `x-` extension entries; any other leftover key is an error.
  pub fn finish(self) -> Result<Vec<(String, Value)>, CborError> {
    if let Some((k, _)) = self.0.iter().find(|(k, _)| !k.starts_with("x-")) {
      return Err(CborError::new(format!("unknown field {k}")));
    }
    Ok(self.0)
  }
}

/// Reads `value` as an unsigned integer; `what` names it in errors.
pub fn as_uint(value: Value, what: &str) -> Result<u64, CborError> {
  match value {
    Value::Integer(i) => u64::try_from(i).map_err(|e| CborError::new(format!("{what}: {e}"))),
    _ => Err(CborError::new(format!(
      "{what} must be an unsigned integer"
    ))),
  }
}

/// Reads `value` as text; `what` names it in errors.
pub fn as_text(value: Value, what: &str) -> Result<String, CborError> {
  match value {
    Value::Text(t) => Ok(t),
    _ => Err(CborError::new(format!("{what} must be text"))),
  }
}

/// Reads `value` as a byte string; `what` names it in errors.
pub fn as_bytes(value: Value, what: &str) -> Result<Vec<u8>, CborError> {
  match value {
    Value::Bytes(b) => Ok(b),
    _ => Err(CborError::new(format!("{what} must be bytes"))),
  }
}

/// Reads `value` as a BLAKE3 hash; `what` names it in errors.
pub fn as_hash(value: Value, what: &str) -> Result<[u8; HASH_LEN], CborError> {
  as_bytes(value, what)?
    .try_into()
    .map_err(|_| CborError::new(format!("{what} must be a hash")))
}

/// Reads `value` as an array; `what` names it in errors.
pub fn as_array(value: Value, what: &str) -> Result<Vec<Value>, CborError> {
  match value {
    Value::Array(items) => Ok(items),
    _ => Err(CborError::new(format!("{what} must be an array"))),
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_record_has_one_valid_encoding() -> Result<(), CborError> {
    let value = MapBuilder::new().uint("b", 1).text("a", "x").build();
    let bytes = canonical_bytes(value)?;
    assert!(decode_canonical(&bytes).is_ok());

    // The same map with its keys out of order hashes differently, so it is refused.
    let mut unsorted = Vec::new();
    let reversed = Value::Map(vec![
      (Value::Text("b".into()), Value::Integer(1.into())),
      (Value::Text("a".into()), Value::Text("x".into())),
    ]);
    ciborium::into_writer(&reversed, &mut unsorted).map_err(|e| CborError::new(e.to_string()))?;
    assert_ne!(unsorted, bytes);
    assert!(decode_canonical(&unsorted).is_err());
    Ok(())
  }

  #[test]
  fn duplicate_keys_are_refused() {
    let value = MapBuilder::new().uint("a", 1).uint("a", 2).build();
    assert!(canonical_bytes(value).is_err());
  }
}
