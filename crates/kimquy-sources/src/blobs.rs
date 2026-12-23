//! The iroh-blobs source: providers in the wider Iroh ecosystem that serve
//! a file under its BLAKE3 hash, which is its ContentID. Identifiers are
//! blob tickets, which name the provider and the hash. Every byte arrives
//! with its `bao` proof against the hash, and shared verification checks it
//! again against the layout record.

use std::io::Write;
use std::ops::Range;
use std::time::Duration;

use bao_tree::io::BaoContentItem;
use iroh::Endpoint;
use iroh::endpoint::Connection;
use iroh_blobs::BlobFormat;
use iroh_blobs::get::fsm::{self, BlobContentNext, ConnectedNext, EndBlobNext};
use iroh_blobs::get::request::get_verified_size;
use iroh_blobs::protocol::{ChunkRanges, ChunkRangesExt, ChunkRangesSeq, GetRequest};
use iroh_blobs::ticket::BlobTicket;
use tokio::runtime::Handle;

use crate::{Source, SourceError};

/// How long a provider may take to accept a connection.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// How long a provider may go without sending the next part of a response.
const STALL: Duration = Duration::from_secs(60);

/// Fetches files from iroh-blobs providers named by blob tickets.
pub struct IrohBlobsSource {
  endpoint: Endpoint,
  runtime: Handle,
}

impl IrohBlobsSource {
  /// A source that connects through `endpoint`, running its requests on
  /// `runtime`. Its methods block, so they are called from blocking threads.
  pub fn new(endpoint: Endpoint, runtime: Handle) -> Self {
    Self { endpoint, runtime }
  }

  async fn connect(&self, ticket: &BlobTicket) -> Result<Connection, SourceError> {
    tokio::time::timeout(
      CONNECT_TIMEOUT,
      self
        .endpoint
        .connect(ticket.addr().clone(), iroh_blobs::ALPN),
    )
    .await
    .map_err(|_| unavailable("the provider did not answer in time"))?
    .map_err(unavailable)
  }

  async fn read_range(
    &self,
    ticket: &BlobTicket,
    range: Range<u64>,
    out: &mut dyn Write,
  ) -> Result<(), SourceError> {
    let connection = self.connect(ticket).await?;
    let request = GetRequest::new(
      ticket.hash(),
      ChunkRangesSeq::from_ranges(vec![ChunkRanges::bytes(range.clone())]),
    );
    let initial = fsm::start(connection, request, Default::default());
    let connected = unless_stalled(initial.next()).await?.map_err(unavailable)?;
    let connected = unless_stalled(connected.next())
      .await?
      .map_err(unavailable)?;
    let ConnectedNext::StartRoot(start) = connected else {
      return Err(unavailable("the provider answered with a collection"));
    };
    let content = unless_stalled(start.next().next()).await?;
    let (mut content, size) = content.map_err(unavailable)?;
    if range.end > size {
      return Err(SourceError::Mismatch);
    }
    let mut position = range.start;
    let end = loop {
      match unless_stalled(content.next()).await? {
        BlobContentNext::More((rest, item)) => {
          if let BaoContentItem::Leaf(leaf) = item.map_err(|_| SourceError::Mismatch)? {
            // Leaves arrive in order and cover whole chunks around the range.
            let leaf_end = leaf.offset + leaf.data.len() as u64;
            if leaf.offset > position {
              return Err(unavailable("the provider left a gap in the range"));
            }
            if leaf_end > position && position < range.end {
              let from = (position - leaf.offset) as usize;
              let to = (leaf_end.min(range.end) - leaf.offset) as usize;
              out.write_all(&leaf.data[from..to])?;
              position = leaf.offset + to as u64;
            }
          }
          content = rest;
        }
        BlobContentNext::Done(end) => break end,
      }
    };
    if let EndBlobNext::Closing(closing) = end.next() {
      let _ = unless_stalled(closing.next()).await;
    }
    if position != range.end {
      return Err(unavailable("the provider sent less than the range"));
    }
    Ok(())
  }
}

/// Waits for one step of an answer, for at most [`STALL`].
async fn unless_stalled<T>(step: impl Future<Output = T>) -> Result<T, SourceError> {
  let stalled = |_| unavailable("the provider stalled");
  tokio::time::timeout(STALL, step).await.map_err(stalled)
}

fn unavailable(e: impl std::fmt::Display) -> SourceError {
  SourceError::Unavailable(e.to_string())
}

fn ticket(identifier: &str) -> Result<BlobTicket, SourceError> {
  let ticket: BlobTicket = identifier
    .parse()
    .map_err(|_| SourceError::Identifier(identifier.into()))?;
  if ticket.format() != BlobFormat::Raw {
    return Err(SourceError::Identifier(identifier.into()));
  }
  Ok(ticket)
}

impl Source for IrohBlobsSource {
  fn name(&self) -> &str {
    "iroh-blobs"
  }

  fn schemes(&self) -> Vec<&str> {
    vec!["iroh-blobs"]
  }

  fn exposes_address(&self) -> bool {
    true
  }

  fn supports_ranges(&self) -> bool {
    true
  }

  fn length(&self, identifier: &str) -> Result<u64, SourceError> {
    let ticket = ticket(identifier)?;
    self.runtime.block_on(async {
      let connection = self.connect(&ticket).await?;
      let (size, _) = tokio::time::timeout(STALL, get_verified_size(&connection, &ticket.hash()))
        .await
        .map_err(|_| unavailable("the provider stalled"))?
        .map_err(|_| SourceError::Mismatch)?;
      Ok(size)
    })
  }

  fn read(
    &self,
    identifier: &str,
    range: Range<u64>,
    out: &mut dyn Write,
  ) -> Result<(), SourceError> {
    if range.is_empty() {
      return Ok(());
    }
    let ticket = ticket(identifier)?;
    self.runtime.block_on(self.read_range(&ticket, range, out))
  }
}
