//! The HTTP(S) source: original archives and mirrors, read with Range
//! requests. Identifiers are `http://` or `https://` URLs.

use std::io::{self, Write};
use std::ops::Range;
use std::time::Duration;

use ureq::tls::TlsConfig;
use ureq::{Agent, Proxy};

use crate::{Source, SourceError};

/// How long a server may take to accept a connection or start answering.
const TIMEOUT: Duration = Duration::from_secs(30);

/// Fetches files over HTTP and HTTPS.
pub struct HttpSource {
  agent: Agent,
  proxied: bool,
}

/// Reads a proxy URL. Only proxies that look up host names themselves are
/// taken, since a lookup by the node would show which servers it reads.
fn proxy_of(url: &str) -> Result<Proxy, SourceError> {
  if !url.starts_with("socks5h://") && !url.starts_with("http://") {
    return Err(unavailable(
      "a proxy is socks5h://<host>:<port> or http://<host>:<port>",
    ));
  }
  Proxy::new(url).map_err(unavailable)
}

impl Default for HttpSource {
  fn default() -> Self {
    Self::with(None)
  }
}

impl HttpSource {
  /// A client that verifies servers against the Mozilla root certificates
  /// with the TLS cryptography of the node's own connections.
  pub fn new() -> Self {
    Self::default()
  }

  /// A client whose every connection and name lookup goes through `proxy`,
  /// a `socks5h://` or `http://` (CONNECT) URL, so servers see the proxy's
  /// address.
  pub fn through(proxy: &str) -> Result<Self, SourceError> {
    proxy_of(proxy).map(|proxy| Self::with(Some(proxy)))
  }

  fn with(proxy: Option<Proxy>) -> Self {
    let tls = TlsConfig::builder()
      .unversioned_rustls_crypto_provider(iroh::tls::default_provider())
      .build();
    let proxied = proxy.is_some();
    let agent = Agent::config_builder()
      .proxy(proxy)
      .tls_config(tls)
      .timeout_connect(Some(TIMEOUT))
      .timeout_recv_response(Some(TIMEOUT))
      .http_status_as_error(false)
      .build()
      .new_agent();
    Self { agent, proxied }
  }

  /// The bytes at `url`, at most `limit` of them, when they arrive within
  /// `timeout`.
  pub fn get(&self, url: &str, limit: u64, timeout: Duration) -> Result<Vec<u8>, SourceError> {
    let response = self
      .agent
      .get(url)
      .config()
      .timeout_global(Some(timeout))
      .build()
      .header("User-Agent", concat!("kimquy/", env!("CARGO_PKG_VERSION")))
      .call()
      .map_err(unavailable)?;
    if !response.status().is_success() {
      return Err(unavailable(format!("HTTP {}", response.status())));
    }
    response
      .into_body()
      .with_config()
      .limit(limit)
      .read_to_vec()
      .map_err(unavailable)
  }

  /// The text at `url`, at most `limit` bytes.
  pub(crate) fn text(&self, url: &str, limit: u64) -> Result<String, SourceError> {
    let response = self
      .agent
      .get(url)
      .header("User-Agent", concat!("kimquy/", env!("CARGO_PKG_VERSION")))
      .call()
      .map_err(unavailable)?;
    if !response.status().is_success() {
      return Err(unavailable(format!("HTTP {}", response.status())));
    }
    response
      .into_body()
      .with_config()
      .limit(limit)
      .read_to_string()
      .map_err(unavailable)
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
    !self.proxied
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
