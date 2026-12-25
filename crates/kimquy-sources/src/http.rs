//! The HTTP(S) source: original archives and mirrors, read with Range
//! requests. Identifiers are `http://` or `https://` URLs.

use std::io::{self, Write};
use std::net::IpAddr;
use std::ops::Range;
use std::time::Duration;

use ureq::http::Uri;
use ureq::tls::TlsConfig;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use ureq::{Agent, Proxy};

use crate::{Source, SourceError};

/// How long a server may take to accept a connection or start answering.
const TIMEOUT: Duration = Duration::from_secs(30);

/// The slowest a server may send, in bytes a second. A source that sends less
/// holds up the group it is read for, which others may have.
const SLOWEST: u64 = 16 * 1024;

/// How long `bytes` of a body may take.
fn patience(bytes: u64) -> Duration {
  TIMEOUT + Duration::from_secs(bytes / SLOWEST)
}

/// Looks host names up and leaves out the addresses of this machine and its
/// networks. Publishers write the URLs that nodes read, and a redirect may
/// lead anywhere, so without it a stranger could have a node call its router.
#[derive(Debug, Default)]
struct PublicResolver {
  names: DefaultResolver,
}

impl Resolver for PublicResolver {
  fn resolve(
    &self,
    uri: &Uri,
    config: &ureq::config::Config,
    timeout: NextTimeout,
  ) -> Result<ResolvedSocketAddrs, ureq::Error> {
    let found = self.names.resolve(uri, config, timeout)?;
    let mut public = self.empty();
    for addr in found.iter().filter(|addr| !is_local(addr.ip())) {
      public.push(*addr);
    }
    if public.is_empty() {
      let refused = "the address belongs to this machine or its network";
      return Err(io::Error::new(io::ErrorKind::PermissionDenied, refused).into());
    }
    Ok(public)
  }
}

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
    Self::with(None, false)
  }
}

impl HttpSource {
  /// A client that verifies servers against the Mozilla root certificates
  /// with the TLS cryptography of the node's own connections. It calls no
  /// address of this machine or its networks.
  pub fn new() -> Self {
    Self::default()
  }

  /// A client that calls servers on this machine and its networks, too, as on
  /// a private network.
  pub fn with_local_addresses() -> Self {
    Self::with(None, true)
  }

  /// A client whose every connection and name lookup goes through `proxy`,
  /// a `socks5h://` or `http://` (CONNECT) URL, so servers see the proxy's
  /// address.
  pub fn through(proxy: &str) -> Result<Self, SourceError> {
    proxy_of(proxy).map(|proxy| Self::with(Some(proxy), true))
  }

  /// `local` says whether it calls local addresses. A proxy looks the names
  /// up itself, and its own address may be local.
  fn with(proxy: Option<Proxy>, local: bool) -> Self {
    let tls = TlsConfig::builder()
      .unversioned_rustls_crypto_provider(iroh::tls::default_provider())
      .build();
    let proxied = proxy.is_some();
    let config = Agent::config_builder()
      .proxy(proxy)
      .tls_config(tls)
      .timeout_connect(Some(TIMEOUT))
      .timeout_recv_response(Some(TIMEOUT))
      .http_status_as_error(false)
      .build();
    let agent = if local {
      config.new_agent()
    } else {
      Agent::with_parts(
        config,
        DefaultConnector::default(),
        PublicResolver::default(),
      )
    };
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

  /// Posts `body`, which is JSON, to `url`, which has to take it within
  /// `timeout`.
  pub fn post_json(&self, url: &str, body: &str, timeout: Duration) -> Result<(), SourceError> {
    let response = self
      .agent
      .post(url)
      .config()
      .timeout_global(Some(timeout))
      .build()
      .header("User-Agent", concat!("kimquy/", env!("CARGO_PKG_VERSION")))
      .header("Content-Type", "application/json")
      .send(body)
      .map_err(unavailable)?;
    if response.status().is_success() {
      Ok(())
    } else {
      Err(unavailable(format!("HTTP {}", response.status())))
    }
  }

  /// The text at `url`, at most `limit` bytes.
  pub(crate) fn text(&self, url: &str, limit: u64) -> Result<String, SourceError> {
    let response = self
      .agent
      .get(url)
      .config()
      .timeout_recv_body(Some(patience(0)))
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
      .read_to_string()
      .map_err(unavailable)
  }
}

/// Whether `url` is a full `https://` or `http://` address with a host.
pub fn is_web_address(url: &str) -> bool {
  (url.starts_with("https://") || url.starts_with("http://"))
    && url
      .parse::<Uri>()
      .is_ok_and(|uri| uri.host().is_some_and(|host| !host.is_empty()))
}

/// Whether `ip` is reachable only from this machine, its networks, or the
/// network of its provider's NAT.
fn is_local(ip: IpAddr) -> bool {
  match ip.to_canonical() {
    IpAddr::V4(ip) => {
      let [a, b, ..] = ip.octets();
      let carrier_nat = a == 100 && (64..128).contains(&b);
      let nowhere = a == 0 || ip.is_broadcast() || ip.is_multicast();
      ip.is_loopback() || ip.is_private() || ip.is_link_local() || carrier_nat || nowhere
    }
    IpAddr::V6(ip) => {
      let nowhere = ip.is_unspecified() || ip.is_multicast();
      ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local() || nowhere
    }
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
      // A server that ignores Range sends what comes before it, too.
      .config()
      .timeout_recv_body(Some(patience(range.end)))
      .build()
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
