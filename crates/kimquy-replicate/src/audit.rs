//! Audits: challenges that a holder still has a shard, checked without the
//! auditor holding it (`docs/design.md`, section 5, "Audits").

use kimquy_content::proof::{chunk_count, verify_chunk};

/// Chunks named in one challenge. A protocol constant.
pub const CHUNKS_PER_CHALLENGE: usize = 8;
/// Failed challenges in a row after which a shard counts as lost.
pub const FAILURES_BEFORE_LOST: u32 = 3;

/// Fresh randomness from the operating system, for chunk picks and nonces.
pub fn random<const N: usize>() -> Result<[u8; N], getrandom::Error> {
  let mut bytes = [0; N];
  getrandom::fill(&mut bytes)?;
  Ok(bytes)
}

/// Picks [`CHUNKS_PER_CHALLENGE`] distinct chunks of a shard of `shard_len`
/// bytes from `seed`, or every chunk of a shorter shard.
pub fn pick_chunks(shard_len: u64, seed: &[u8; 32]) -> Vec<u64> {
  let count = chunk_count(shard_len);
  let wanted = usize::try_from(count).map_or(CHUNKS_PER_CHALLENGE, |c| c.min(CHUNKS_PER_CHALLENGE));
  let mut reader = blake3::Hasher::new_derive_key("kimquy-audit-chunks-v1")
    .update(seed)
    .finalize_xof();
  let mut chunks = Vec::with_capacity(wanted);
  while chunks.len() < wanted {
    let mut draw = [0; 8];
    reader.fill(&mut draw);
    let chunk = u64::from_le_bytes(draw) % count;
    if !chunks.contains(&chunk) {
      chunks.push(chunk);
    }
  }
  chunks
}

/// Whether `proofs` prove every chunk in `chunks` of the shard whose hash is
/// `shard_hash`, in order.
pub fn passes(shard_hash: &[u8; 32], chunks: &[u64], proofs: &[Vec<u8>]) -> bool {
  chunks.len() == proofs.len()
    && chunks
      .iter()
      .zip(proofs)
      .all(|(&chunk, proof)| verify_chunk(shard_hash, chunk, proof).is_some())
}
