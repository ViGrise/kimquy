//! Bridge lines: a relay reachable only through a pluggable transport.

use std::net::SocketAddr;

use crate::WireError;

/// A bridge, written as `<transport> <ip:port> <relay URL> [key=value ...]`,
/// for example
/// `obfs4 192.0.2.3:443 https://relay.example.org cert=AbC iat-mode=0`.
/// The arguments are those the transport needs, as in Tor bridge lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bridge {
  /// The transport, such as `obfs4`.
  pub transport: String,
  /// Where the transport connects.
  pub addr: SocketAddr,
  /// Host of the relay the bridge leads to.
  pub relay_host: String,
  /// Port of the relay the bridge leads to.
  pub relay_port: u16,
  /// The transport's arguments, in order.
  pub args: Vec<(String, String)>,
}

impl std::fmt::Display for Bridge {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    let host = if self.relay_host.contains(':') {
      format!("[{}]", self.relay_host)
    } else {
      self.relay_host.clone()
    };
    write!(f, "{} {} https://{host}", self.transport, self.addr)?;
    if self.relay_port != 443 {
      write!(f, ":{}", self.relay_port)?;
    }
    for (key, value) in &self.args {
      write!(f, " {key}={value}")?;
    }
    Ok(())
  }
}

impl std::str::FromStr for Bridge {
  type Err = WireError;

  fn from_str(line: &str) -> Result<Self, WireError> {
    let bad = |why: &str| WireError::Bridge(format!("{line:?}: {why}"));
    let mut words = line.split_whitespace();
    let transport = words.next().ok_or_else(|| bad("empty"))?.to_string();
    let addr = words
      .next()
      .and_then(|a| a.parse().ok())
      .ok_or_else(|| bad("the second word is an IP address and port"))?;
    let relay = words
      .next()
      .ok_or_else(|| bad("the third word is the relay URL"))?;
    let (relay_host, relay_port) = relay_endpoint(relay).map_err(|why| bad(&why))?;
    let args = words
      .map(|word| {
        word
          .split_once('=')
          .map(|(k, v)| (k.to_string(), v.to_string()))
          .ok_or_else(|| bad("arguments are key=value"))
      })
      .collect::<Result<_, _>>()?;
    Ok(Self {
      transport,
      addr,
      relay_host,
      relay_port,
      args,
    })
  }
}

/// The host, lowercase and without a final dot or brackets, and the port
/// of a relay URL such as `https://relay.example.org`.
pub fn relay_endpoint(url: &str) -> Result<(String, u16), String> {
  let (scheme, rest) = url
    .split_once("://")
    .ok_or("the relay URL starts with https:// or http://")?;
  let default_port = match scheme {
    "https" => 443,
    "http" => 80,
    _ => return Err("the relay URL starts with https:// or http://".into()),
  };
  let authority = rest.split('/').next().unwrap_or_default();
  let (host, port) = match authority.strip_prefix('[') {
    Some(bracketed) => {
      let (host, after) = bracketed
        .split_once(']')
        .ok_or("unclosed [ in the relay URL")?;
      (host.to_string(), after.strip_prefix(':'))
    }
    None => match authority.rsplit_once(':') {
      Some((host, port)) => (host.to_string(), Some(port)),
      None => (authority.to_string(), None),
    },
  };
  let port = match port {
    Some(port) => port.parse().map_err(|_| "invalid relay port".to_string())?,
    None => default_port,
  };
  if host.is_empty() {
    return Err("the relay URL has no host".into());
  }
  Ok((host.trim_end_matches('.').to_ascii_lowercase(), port))
}

impl Bridge {
  /// Whether the bridge leads to `host:port`.
  pub fn leads_to(&self, host: &str, port: u16) -> bool {
    self.relay_port == port && self.relay_host == host.trim_end_matches('.').to_ascii_lowercase()
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_bridge_line_names_transport_address_relay_and_arguments() -> Result<(), WireError> {
    let bridge: Bridge =
      "obfs4 192.0.2.3:443 https://Relay.Example.org./ cert=Ab+c/d= iat-mode=0".parse()?;
    assert_eq!(bridge.transport, "obfs4");
    assert!(bridge.leads_to("relay.example.org", 443));
    assert!(!bridge.leads_to("relay.example.org", 80));
    assert_eq!(bridge.args[0], ("cert".into(), "Ab+c/d=".into()));
    let custom: Bridge = "snowflake 192.0.2.4:80 http://relay.example.org:8080".parse()?;
    assert!(custom.leads_to("relay.example.org", 8080));
    let v6: Bridge = "obfs4 [2001:db8::1]:443 https://[2001:db8::2]".parse()?;
    assert!(v6.leads_to("2001:db8::2", 443));
    assert!(
      "obfs4 relay.example.org https://x"
        .parse::<Bridge>()
        .is_err()
    );
    assert!("obfs4 192.0.2.3:443 ftp://x".parse::<Bridge>().is_err());
    Ok(())
  }
}
