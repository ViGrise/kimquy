//! The SOCKS5 client side (RFC 1928, RFC 1929) that pluggable transports
//! expose, with transport arguments passed as the username and password as
//! the pluggable transport specification describes.

use std::net::{IpAddr, SocketAddr};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::WireError;

fn fail(message: impl Into<String>) -> WireError {
  WireError::Socks(message.into())
}

/// Encodes transport arguments as `k=v;k=v`, with `\`, `=` and `;` escaped
/// by a backslash.
pub fn encode_args(args: &[(String, String)]) -> String {
  let escape = |text: &str| {
    text
      .chars()
      .flat_map(|c| match c {
        '\\' | '=' | ';' => vec!['\\', c],
        c => vec![c],
      })
      .collect::<String>()
  };
  args
    .iter()
    .map(|(k, v)| format!("{}={}", escape(k), escape(v)))
    .collect::<Vec<_>>()
    .join(";")
}

/// Opens a connection to `target` through the SOCKS5 server at `proxy`,
/// passing `args` to the transport behind it.
pub async fn connect(
  proxy: SocketAddr,
  target: SocketAddr,
  args: &[(String, String)],
) -> Result<TcpStream, WireError> {
  let mut stream = TcpStream::connect(proxy).await?;
  let encoded = encode_args(args).into_bytes();
  let method = if encoded.is_empty() { 0 } else { 2 };
  stream.write_all(&[5, 1, method]).await?;
  let mut choice = [0; 2];
  stream.read_exact(&mut choice).await?;
  if choice != [5, method] {
    return Err(fail("the server refused the authentication method"));
  }
  if method == 2 {
    // Arguments longer than one field continue in the password; a short
    // list leaves the password a single NUL byte.
    if encoded.len() > 510 {
      return Err(fail("transport arguments longer than 510 bytes"));
    }
    let (user, pass) = encoded.split_at(encoded.len().min(255));
    let pass: &[u8] = if pass.is_empty() { &[0] } else { pass };
    let mut auth = vec![1, user.len() as u8];
    auth.extend_from_slice(user);
    auth.push(pass.len() as u8);
    auth.extend_from_slice(pass);
    stream.write_all(&auth).await?;
    let mut status = [0; 2];
    stream.read_exact(&mut status).await?;
    if status[1] != 0 {
      return Err(fail("the transport refused the arguments"));
    }
  }
  let mut request = vec![5, 1, 0];
  match target.ip() {
    IpAddr::V4(ip) => {
      request.push(1);
      request.extend_from_slice(&ip.octets());
    }
    IpAddr::V6(ip) => {
      request.push(4);
      request.extend_from_slice(&ip.octets());
    }
  }
  request.extend_from_slice(&target.port().to_be_bytes());
  stream.write_all(&request).await?;
  let mut reply = [0; 4];
  stream.read_exact(&mut reply).await?;
  if reply[0] != 5 || reply[1] != 0 {
    return Err(fail(format!("connect failed with reply {}", reply[1])));
  }
  let bound = match reply[3] {
    1 => 4,
    4 => 16,
    3 => usize::from(stream.read_u8().await?),
    _ => return Err(fail("unknown address type in the reply")),
  };
  let mut rest = vec![0; bound + 2];
  stream.read_exact(&mut rest).await?;
  Ok(stream)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn arguments_escape_separators() {
    let args = vec![
      ("cert".to_string(), "a=b;c\\".to_string()),
      ("iat-mode".to_string(), "0".to_string()),
    ];
    assert_eq!(encode_args(&args), "cert=a\\=b\\;c\\\\;iat-mode=0");
  }
}
