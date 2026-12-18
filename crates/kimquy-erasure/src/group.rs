//! Encoding one group into shards and rebuilding it from any sufficient subset.

use std::io::{self, Write};

use reed_solomon_simd::{ReedSolomonDecoder, ReedSolomonEncoder};

use crate::{CodingParams, ErasureError};

/// Bytes per shard for a group of `group_len` bytes: the group length divided
/// by the data shard count, rounded up to an even number, because the codec
/// works on pairs of bytes. A full group gives exactly one block per shard.
pub fn shard_size(group_len: u64, params: CodingParams) -> usize {
  let size = group_len.div_ceil(params.data() as u64).max(2);
  (size + size % 2) as usize
}

/// Encodes groups one after another, reusing the codec's working space, so
/// memory stays at one group plus that space whatever the file size.
pub struct GroupEncoder {
  params: CodingParams,
  codec: Option<ReedSolomonEncoder>,
  padded: Vec<u8>,
}

impl GroupEncoder {
  /// An encoder for groups coded with `params`.
  pub fn new(params: CodingParams) -> Self {
    Self {
      params,
      codec: None,
      padded: Vec::new(),
    }
  }

  /// Encodes one group and calls `emit(index, shard)` for every shard in
  /// index order: data shards first, as slices of the group (the last padded
  /// with zeros), then parity shards.
  pub fn encode(
    &mut self,
    group: &[u8],
    mut emit: impl FnMut(usize, &[u8]) -> Result<(), ErasureError>,
  ) -> Result<(), ErasureError> {
    let (data, parity) = (self.params.data(), self.params.parity());
    let size = shard_size(group.len() as u64, self.params);
    let codec = match &mut self.codec {
      Some(codec) => {
        codec.reset(data, parity, size)?;
        codec
      }
      None => self
        .codec
        .insert(ReedSolomonEncoder::new(data, parity, size)?),
    };
    for i in 0..data {
      let start = (i * size).min(group.len());
      let end = ((i + 1) * size).min(group.len());
      let shard = if end - start == size {
        &group[start..end]
      } else {
        self.padded.clear();
        self.padded.extend_from_slice(&group[start..end]);
        self.padded.resize(size, 0);
        &self.padded
      };
      codec.add_original_shard(shard)?;
      emit(i, shard)?;
    }
    for (j, shard) in codec.encode()?.recovery_iter().enumerate() {
      emit(data + j, shard)?;
    }
    Ok(())
  }
}

/// Rebuilds groups one after another, reusing the codec's working space.
pub struct GroupDecoder {
  params: CodingParams,
  codec: Option<ReedSolomonDecoder>,
}

impl GroupDecoder {
  /// A decoder for groups coded with `params`.
  pub fn new(params: CodingParams) -> Self {
    Self {
      params,
      codec: None,
    }
  }

  /// Writes the `group_len` bytes of a group to `out`, rebuilt from its
  /// shards. `shards` has one entry per shard index; entries known to be
  /// correct are `Some`, and at least as many as the data shard count must be.
  /// When every data shard is present they are written as they are.
  pub fn decode(
    &mut self,
    shards: &[Option<Vec<u8>>],
    group_len: u64,
    out: &mut impl Write,
  ) -> Result<(), ErasureError> {
    let (data, parity) = (self.params.data(), self.params.parity());
    let present = shards.iter().filter(|s| s.is_some()).count();
    let not_enough = || ErasureError::NotEnoughShards {
      present,
      needed: data,
    };
    if shards.len() != self.params.total() || !self.params.is_recoverable(present) {
      return Err(not_enough());
    }
    let mut left = group_len as usize;
    let mut write = |bytes: &[u8], out: &mut dyn Write| -> io::Result<()> {
      let n = bytes.len().min(left);
      left -= n;
      out.write_all(&bytes[..n])
    };
    if shards[..data].iter().all(Option::is_some) {
      for shard in shards[..data].iter().flatten() {
        write(shard, out)?;
      }
      return Ok(());
    }
    let size = shard_size(group_len, self.params);
    let codec = match &mut self.codec {
      Some(codec) => {
        codec.reset(data, parity, size)?;
        codec
      }
      None => self
        .codec
        .insert(ReedSolomonDecoder::new(data, parity, size)?),
    };
    let mut added = 0;
    for (i, shard) in shards.iter().enumerate() {
      let Some(shard) = shard else { continue };
      if added == data {
        break;
      }
      if i < data {
        codec.add_original_shard(i, shard)?;
      } else {
        codec.add_recovery_shard(i - data, shard)?;
      }
      added += 1;
    }
    let restored = codec.decode()?;
    for (i, shard) in shards[..data].iter().enumerate() {
      let bytes = match shard {
        Some(bytes) => bytes.as_slice(),
        None => restored.restored_original(i).ok_or_else(not_enough)?,
      };
      write(bytes, out)?;
    }
    Ok(())
  }
}

/// Encodes one group into all its shards. [`GroupEncoder`] does the same
/// without holding every shard at once.
pub fn encode_group(group: &[u8], params: CodingParams) -> Result<Vec<Vec<u8>>, ErasureError> {
  let mut shards = Vec::with_capacity(params.total());
  GroupEncoder::new(params).encode(group, |_, shard| {
    shards.push(shard.to_vec());
    Ok(())
  })?;
  Ok(shards)
}

/// Rebuilds one group into memory; see [`GroupDecoder::decode`].
pub fn reconstruct_group(
  shards: &[Option<Vec<u8>>],
  group_len: u64,
  params: CodingParams,
) -> Result<Vec<u8>, ErasureError> {
  let mut group = Vec::with_capacity(group_len as usize);
  GroupDecoder::new(params).decode(shards, group_len, &mut group)?;
  Ok(group)
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::error::Error;

  fn noise(len: usize, seed: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0u8; len];
    blake3::Hasher::new()
      .update(seed)
      .finalize_xof()
      .fill(&mut bytes);
    bytes
  }

  #[test]
  fn rebuilds_from_parity_alone_and_from_a_mix() -> Result<(), Box<dyn Error>> {
    let params = CodingParams::DEFAULT;
    let group = noise(3 * 1024 * 1024 + 7, b"group");
    let shards = encode_group(&group, params)?;
    assert_eq!(shards.len(), params.total());

    let only_parity: Vec<_> = shards
      .iter()
      .enumerate()
      .map(|(i, s)| (i >= params.total() - params.data()).then(|| s.clone()))
      .collect();
    assert_eq!(
      reconstruct_group(&only_parity, group.len() as u64, params)?,
      group
    );

    let every_fourth: Vec<_> = shards
      .iter()
      .enumerate()
      .map(|(i, s)| (i % 4 == 1).then(|| s.clone()))
      .collect();
    assert_eq!(
      reconstruct_group(&every_fourth, group.len() as u64, params)?,
      group
    );
    Ok(())
  }

  #[test]
  fn refuses_to_rebuild_with_too_few_shards() -> Result<(), Box<dyn Error>> {
    let params = CodingParams::DEFAULT;
    let group = noise(1000, b"small");
    let shards = encode_group(&group, params)?;
    let too_few: Vec<_> = shards
      .iter()
      .enumerate()
      .map(|(i, s)| (i < params.data() - 1).then(|| s.clone()))
      .collect();
    assert!(matches!(
      reconstruct_group(&too_few, group.len() as u64, params),
      Err(ErasureError::NotEnoughShards { .. })
    ));
    Ok(())
  }
}
