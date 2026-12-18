//! Chunk proofs: a 1 KiB chunk of an object, proven against the object's
//! BLAKE3 hash.
//!
//! BLAKE3 is a Merkle tree over 1 KiB chunks, so a chunk and the sibling
//! hashes on its path to the root prove it belongs to an object whose hash
//! is known, without the verifier holding the object. A proof is a `bao`
//! slice of the chunk: the object length as 8 little-endian bytes, the
//! parent nodes from the root down, and the chunk.

use std::io::{Cursor, Read};

/// Size of a chunk: the BLAKE3 chunk size.
pub const CHUNK_LEN: u64 = 1024;

/// Number of chunks of an object of `len` bytes; an empty object has one.
pub fn chunk_count(len: u64) -> u64 {
  len.div_ceil(CHUNK_LEN).max(1)
}

/// Proofs of the chunks `chunks` of `object`, in order. `None` when a chunk
/// lies past the end of the object.
pub fn prove_chunks(object: &[u8], chunks: &[u64]) -> Option<Vec<Vec<u8>>> {
  let count = chunk_count(object.len() as u64);
  if chunks.iter().any(|&chunk| chunk >= count) {
    return None;
  }
  let (outboard, _) = bao::encode::outboard(object);
  chunks
    .iter()
    .map(|&chunk| {
      let mut extractor = bao::encode::SliceExtractor::new_outboard(
        Cursor::new(object),
        Cursor::new(&outboard),
        chunk * CHUNK_LEN,
        CHUNK_LEN,
      );
      let mut proof = Vec::new();
      extractor.read_to_end(&mut proof).ok()?;
      Some(proof)
    })
    .collect()
}

/// The chunk `chunk` of the object whose BLAKE3 hash is `hash`, when `proof`
/// proves it; `None` otherwise.
pub fn verify_chunk(hash: &[u8; 32], chunk: u64, proof: &[u8]) -> Option<Vec<u8>> {
  // The length prefix and one parent per level bound a proof's size.
  const MAX_PROOF: usize = 8 + 64 * 64 + CHUNK_LEN as usize;
  if proof.len() > MAX_PROOF {
    return None;
  }
  let mut decoder = bao::decode::SliceDecoder::new(
    proof,
    &blake3::Hash::from_bytes(*hash),
    chunk.checked_mul(CHUNK_LEN)?,
    CHUNK_LEN,
  );
  let mut bytes = Vec::new();
  decoder.read_to_end(&mut bytes).ok()?;
  // A chunk index past the end decodes as the last chunk; refuse it.
  let len = u64::from_le_bytes(proof.get(..8)?.try_into().ok()?);
  (chunk < chunk_count(len)).then_some(bytes)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_chunk_proves_against_the_hash_and_nothing_else() -> Result<(), &'static str> {
    let object: Vec<u8> = (0..300_000u32).map(|n| (n * 7 + n / 1024) as u8).collect();
    let hash = *blake3::hash(&object).as_bytes();
    let last = chunk_count(object.len() as u64) - 1;
    let proofs = prove_chunks(&object, &[0, 17, last]).ok_or("proofs")?;
    for (chunk, proof) in [0, 17, last].into_iter().zip(&proofs) {
      let start = (chunk * CHUNK_LEN) as usize;
      let end = (start + CHUNK_LEN as usize).min(object.len());
      assert_eq!(
        verify_chunk(&hash, chunk, proof).as_deref(),
        Some(&object[start..end])
      );
    }
    // A proof of another chunk, a changed byte or another hash fails.
    assert!(verify_chunk(&hash, 18, &proofs[1]).is_none());
    let mut changed = proofs[1].clone();
    let at = changed.len() - 1;
    changed[at] ^= 1;
    assert!(verify_chunk(&hash, 17, &changed).is_none());
    assert!(verify_chunk(&[0; 32], 17, &proofs[1]).is_none());
    assert!(verify_chunk(&hash, last + 1, &proofs[2]).is_none());
    assert!(prove_chunks(&object, &[last + 1]).is_none());
    Ok(())
  }
}
