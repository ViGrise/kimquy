//! Nodes on other machines that the app shows in place of its own.
//!
//! A remote node serves `kimquy-api` over HTTP (`web.listen`). The app keeps
//! each one's address and access token in a file only this user reads, and
//! makes every call itself, so the token never reaches the page and the page
//! needs no network access.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ureq::Agent;
use ureq::tls::TlsConfig;

/// How long a remote node may take to answer one call.
const TIMEOUT: Duration = Duration::from_secs(60);

/// A remote node as the page sees it, without its token.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RemoteNode {
  /// The name the person gave it.
  pub name: String,
  /// The address of its web interface, such as `http://192.0.2.5:8433`.
  pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Saved {
  #[serde(flatten)]
  node: RemoteNode,
  token: String,
}

/// The remote nodes this user added, kept in a file of their own.
pub struct Remotes {
  file: PathBuf,
  nodes: Mutex<Vec<Saved>>,
  agent: Agent,
}

impl Remotes {
  /// The nodes saved in `file`; none when it does not exist yet.
  pub fn open(file: PathBuf) -> Result<Self, String> {
    let nodes = match fs::read_to_string(&file) {
      Ok(text) => serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?,
      Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
      Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    let tls = TlsConfig::builder()
      .unversioned_rustls_crypto_provider(kimquy_net::tls_crypto_provider())
      .build();
    let agent = Agent::config_builder()
      .tls_config(tls)
      .timeout_global(Some(TIMEOUT))
      .http_status_as_error(false)
      .build()
      .new_agent();
    Ok(Self {
      file,
      nodes: Mutex::new(nodes),
      agent,
    })
  }

  /// The saved nodes, in the order they were added.
  pub fn list(&self) -> Vec<RemoteNode> {
    self.locked().iter().map(|s| s.node.clone()).collect()
  }

  /// Adds the node whose web address is `address`, as `kimquy run` prints it
  /// with its token after `#`, once it answers.
  pub fn add(&self, name: &str, address: &str) -> Result<RemoteNode, String> {
    let (url, token) = parse_address(address)?;
    let name = name.trim();
    let saved = Saved {
      node: RemoteNode {
        name: if name.is_empty() {
          url.clone()
        } else {
          name.to_string()
        },
        url,
      },
      token,
    };
    // A node that does not answer, or refuses the token, is not saved.
    self.request(&saved, &serde_json::json!({ "method": "state" }))?;
    let mut nodes = self.locked();
    nodes.retain(|s| s.node.url != saved.node.url);
    nodes.push(saved.clone());
    write(&self.file, &nodes)?;
    Ok(saved.node)
  }

  /// Forgets the node at `url`.
  pub fn remove(&self, url: &str) -> Result<(), String> {
    let mut nodes = self.locked();
    nodes.retain(|s| s.node.url != url);
    write(&self.file, &nodes)
  }

  /// The page with the terminal of the node at `url`, which must be a saved
  /// one.
  pub fn terminal(&self, url: &str) -> Result<String, String> {
    Ok(format!("{}/terminal", self.find(url)?.node.url))
  }

  /// Makes one call of `kimquy-api` on the node at `url`.
  pub fn call(&self, url: &str, request: &Value) -> Result<Value, String> {
    let saved = self.find(url)?;
    self.request(&saved, request)
  }

  /// Writes the file with ContentID `content` from the node at `url` to `out`,
  /// replacing `out` only once the whole file arrived.
  pub fn save_file(&self, url: &str, content: &str, out: &Path) -> Result<(), String> {
    self.save(url, &format!("/api/files/{content}"), &[], out)
  }

  /// Writes the file at `path` below `root`, a folder the node at `url` shows,
  /// to `out`, as [`Remotes::save_file`] does.
  pub fn save_folder_file(
    &self,
    url: &str,
    root: &str,
    path: &str,
    out: &Path,
  ) -> Result<(), String> {
    let named = [("root", root), ("path", path)];
    self.save(url, "/api/folder-files", &named, out)
  }

  fn save(&self, url: &str, at: &str, named: &[(&str, &str)], out: &Path) -> Result<(), String> {
    let saved = self.find(url)?;
    let mut response = self
      .agent
      .get(format!("{}{at}", saved.node.url))
      .query_pairs(named.iter().copied())
      // The node may read a large file from others before it sends the first
      // byte, and sending it takes as long as it takes.
      .config()
      .timeout_global(None)
      .timeout_connect(Some(TIMEOUT))
      .build()
      .header("Authorization", format!("Bearer {}", saved.token))
      .call()
      .map_err(|e| unreachable_node(&saved.node, &e))?;
    if !response.status().is_success() {
      return Err(answer_error(
        response.status().as_u16(),
        response.body_mut().read_to_string().ok(),
      ));
    }
    let mut partial = out.to_path_buf().into_os_string();
    partial.push(".kimquy-new");
    let partial = PathBuf::from(partial);
    let received = fs::File::create(&partial).and_then(|mut file| {
      io::copy(&mut response.body_mut().as_reader(), &mut file)?;
      file.sync_all()?;
      fs::rename(&partial, out)
    });
    if received.is_err() {
      let _ = fs::remove_file(&partial);
    }
    received.map_err(|e| e.to_string())
  }

  /// Sends a piece of the file `id`, of which `at` bytes are there, to the
  /// node at `url`, and returns the status and the body of its answer.
  pub fn upload(&self, url: &str, id: &str, at: &str, piece: &[u8]) -> Result<Value, String> {
    let saved = self.find(url)?;
    let mut response = self
      .agent
      .put(format!("{}/api/uploads/{id}/{at}", saved.node.url))
      // A slow line takes longer for a piece than a node for a call.
      .config()
      .timeout_global(Some(10 * TIMEOUT))
      .timeout_connect(Some(TIMEOUT))
      .build()
      .header("Authorization", format!("Bearer {}", saved.token))
      .send(piece)
      .map_err(|e| unreachable_node(&saved.node, &e))?;
    let status = response.status().as_u16();
    let body = response.body_mut().read_to_string().unwrap_or_default();
    Ok(serde_json::json!({ "status": status, "body": body }))
  }

  fn request(&self, saved: &Saved, request: &Value) -> Result<Value, String> {
    let mut response = self
      .agent
      .post(format!("{}/api/call", saved.node.url))
      .header("Authorization", format!("Bearer {}", saved.token))
      .send_json(request)
      .map_err(|e| unreachable_node(&saved.node, &e))?;
    let status = response.status().as_u16();
    let text = response
      .body_mut()
      .read_to_string()
      .map_err(|e| e.to_string())?;
    if !(200..300).contains(&status) {
      return Err(answer_error(status, Some(text)));
    }
    serde_json::from_str(&text).map_err(|e| format!("the node's answer is not JSON: {e}"))
  }

  fn find(&self, url: &str) -> Result<Saved, String> {
    self
      .locked()
      .iter()
      .find(|s| s.node.url == url)
      .cloned()
      .ok_or_else(|| format!("no saved node has the address {url}"))
  }

  fn locked(&self) -> std::sync::MutexGuard<'_, Vec<Saved>> {
    self
      .nodes
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner)
  }
}

/// The address and token of a node's web interface, alone or in the line that
/// `kimquy run` logs, which ends with `http://127.0.0.1:8433/#<token>`.
fn parse_address(address: &str) -> Result<(String, String), String> {
  let line = address.trim();
  let start = ["http://", "https://"].iter().filter_map(|s| line.find(s));
  let line = &line[start.min().unwrap_or(0)..];
  let (url, token) = line
    .split_once('#')
    .ok_or("the address has no access token after #; copy the whole address `kimquy run` logs")?;
  let token = token.trim();
  if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
    return Err("the access token after # is not 64 hexadecimal digits".into());
  }
  let url = url.trim().trim_end_matches('/');
  if !(url.starts_with("http://") || url.starts_with("https://")) || url.len() <= "https://".len() {
    return Err("the address starts with http:// or https://".into());
  }
  Ok((url.to_string(), token.to_ascii_lowercase()))
}

fn unreachable_node(node: &RemoteNode, error: &ureq::Error) -> String {
  format!("{} cannot be reached: {error}", node.url)
}

fn answer_error(status: u16, body: Option<String>) -> String {
  if status == 401 {
    return "the node does not accept this access token; it changes when the node's store folder does".into();
  }
  let message = body
    .as_deref()
    .and_then(|text| serde_json::from_str::<Value>(text).ok())
    .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_string));
  message.unwrap_or_else(|| format!("the node answered {status}"))
}

/// Writes the saved nodes, readable by this user alone.
fn write(file: &Path, nodes: &[Saved]) -> Result<(), String> {
  if let Some(folder) = file.parent() {
    fs::create_dir_all(folder).map_err(|e| e.to_string())?;
  }
  let text = serde_json::to_string_pretty(nodes).map_err(|e| e.to_string())?;
  write_private(file, text.as_bytes())
}

/// Writes `file` as a whole, readable by this user alone.
pub fn write_private(file: &Path, bytes: &[u8]) -> Result<(), String> {
  let mut partial = file.to_path_buf().into_os_string();
  partial.push(".partial");
  let partial = PathBuf::from(partial);
  // One left by a write that did not end may have other permissions.
  let _ = fs::remove_file(&partial);
  let mut options = fs::OpenOptions::new();
  options.write(true).create_new(true);
  #[cfg(unix)]
  std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
  options
    .open(&partial)
    .and_then(|mut new| new.write_all(bytes).and_then(|()| new.sync_all()))
    .and_then(|()| fs::rename(&partial, file))
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
  use std::error::Error;
  use std::net::TcpListener;

  use rustls::NamedGroup;
  use rustls::server::Acceptor;

  use super::{Remotes, parse_address};

  #[test]
  fn calls_over_https_offer_the_post_quantum_key_exchange_first() -> Result<(), Box<dyn Error>> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = format!("https://{}/#{}", listener.local_addr()?, "a".repeat(64));
    let remotes = Remotes::open(std::env::temp_dir().join("kimquy-no-such-folder/remotes.json"))?;
    let client = std::thread::spawn(move || remotes.add("node", &address).is_err());

    let (mut stream, _) = listener.accept()?;
    let mut acceptor = Acceptor::default();
    let groups = loop {
      acceptor.read_tls(&mut stream)?;
      if let Some(accepted) = acceptor.accept().map_err(|(e, _)| e)? {
        let hello = accepted.client_hello();
        break hello.named_groups().unwrap_or_default().to_vec();
      }
    };
    // The server ends here without a certificate, so the node is not saved.
    drop(stream);
    assert_eq!(groups.first(), Some(&NamedGroup::X25519MLKEM768));
    assert!(client.join().is_ok_and(|refused| refused));
    Ok(())
  }

  #[test]
  fn the_line_kimquy_run_logs_is_an_address() {
    let token = "3acb8d5071cebc2114587422534519d9bfdf532612c96d900eea985ba5c96de2";
    for line in [
      format!("INFO kimquy::terminal: Open the web interface at http://127.0.0.1:8433/#{token}"),
      format!("  https://node.example.org/#{}  ", token.to_uppercase()),
    ] {
      let (url, read) = parse_address(&line).unwrap_or_default();
      assert!(url.starts_with("http"), "{line}");
      assert!(!url.ends_with('/'), "{line}");
      assert_eq!(read, token, "{line}");
    }
    for refused in [
      "http://127.0.0.1:8433/".to_string(),
      format!("ftp://host/#{token}"),
      "http://host/#short".to_string(),
    ] {
      assert!(parse_address(&refused).is_err(), "{refused}");
    }
  }
}
