//! The HTTP(S) source: original archives and mirrors, read with Range
//! requests. Identifiers are `http://` or `https://` URLs.

use std::io::{self, Write};
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use ureq::Agent;
use ureq::tls::TlsConfig;

use crate::{Source, SourceError};

/// How long a server may take to accept a connection or start answering.
const TIMEOUT: Duration = Duration::from_secs(30);

/// Fetches files over HTTP and HTTPS.
pub struct HttpSource {
  agent: Agent,
}

impl Default for HttpSource {
  fn default() -> Self {
    Self::new()
  }
}

impl HttpSource {
  /// A client that verifies servers against the Mozilla root certificates
  /// with `ring` for TLS.
  pub fn new() -> Self {
    // rustls offers its ring provider only through this function. What a
    // source returns is checked against hashes, so key exchange without
    // post-quantum groups does not change which bytes are accepted.
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let tls = TlsConfig::builder()
      .unversioned_rustls_crypto_provider(Arc::new(provider))
      .build();
    let agent = Agent::config_builder()
      .tls_config(tls)
      .timeout_connect(Some(TIMEOUT))
      .timeout_recv_response(Some(TIMEOUT))
      .http_status_as_error(false)
      .build()
      .new_agent();
    Self { agent }
  }
}

fn url(identifier: &str) -> Result<&str, SourceError> {
  if identifier.starts_with("http://") || identifier.starts_with("https://") {
    Ok(identifier)
  } else {
    Err(SourceError::Identifier(identifier.into()))
  }
}

fn unavailable(e: impl std::fmt::Display) -> SourceError {
  SourceError::Unavailable(e.to_string())
}

impl Source for HttpSource {
  fn name(&self) -> &str {
    "http"
  }

  fn schemes(&self) -> Vec<&str> {
    vec!["http", "https"]
  }

  fn exposes_address(&self) -> bool {
    true
  }

  fn supports_ranges(&self) -> bool {
    true
  }

  fn length(&self, identifier: &str) -> Result<u64, SourceError> {
    let response = self
      .agent
      .head(url(identifier)?)
      .call()
      .map_err(unavailable)?;
    if !response.status().is_success() {
      return Err(unavailable(format!("HTTP {}", response.status())));
    }
    response
      .headers()
      .get("content-length")
      .and_then(|v| v.to_str().ok())
      .and_then(|v| v.parse().ok())
      .ok_or_else(|| unavailable("the server sent no length"))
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
    let response = self
      .agent
      .get(url(identifier)?)
      .header("Range", format!("bytes={}-{}", range.start, range.end - 1))
      .call()
      .map_err(unavailable)?;
    let status = response.status().as_u16();
    // A server that ignores Range sends the whole file, usable only from its start.
    let skip = match status {
      206 => 0,
      200 => range.start,
      _ => return Err(unavailable(format!("HTTP {status}"))),
    };
    let wanted = range.end - range.start;
    let mut body = response.into_body().into_reader();
    io::copy(&mut io::Read::take(&mut body, skip), &mut io::sink())?;
    let copied = io::copy(&mut io::Read::take(&mut body, wanted), out)?;
    if copied != wanted {
      return Err(unavailable("the server sent fewer bytes than asked"));
    }
    Ok(())
  }
}
