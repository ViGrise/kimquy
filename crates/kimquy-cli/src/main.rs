//! The `kimquy` command.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, Subcommand};
use kimquy_catalog::{CatalogId, Jurisdictions, License, RemovalReason};
use kimquy_content::ContentId;
use kimquy_node::{Catalogs, FileInfo, Node, NodeConfig, Origin, Scope};

/// Kimquy: a decentralized network that preserves openly licensed and
/// public-domain content.
#[derive(Parser)]
#[command(name = "kimquy", version)]
struct Cli {
  /// Store folder; `$KIMQUY_STORE`, or `~/Kimquy/store`.
  #[arg(long, global = true)]
  store: Option<PathBuf>,
  /// Configuration file; `$KIMQUY_CONFIG`, or `~/Kimquy/kimquy.toml`.
  #[arg(long, global = true)]
  config: Option<PathBuf>,
  #[command(subcommand)]
  command: Command,
}

#[derive(Subcommand)]
enum Command {
  /// Runs the node until interrupted.
  Run {
    /// Seconds between upkeep rounds.
    #[arg(long, default_value_t = 600)]
    interval: u64,
  },
  /// Shows configuration options.
  Config {
    #[command(subcommand)]
    command: ConfigCommand,
  },
  /// Creates and lists catalogs.
  Catalog {
    #[command(subcommand)]
    command: CatalogCommand,
  },
  /// Publishes a file in a catalog this node publishes.
  Publish {
    /// The file.
    file: PathBuf,
    /// The catalog, as 64 hexadecimal digits.
    #[arg(long)]
    catalog: CatalogId,
    /// License: an SPDX expression, `public-domain`, `LicenseRef-own-work` or `unknown`.
    #[arg(long)]
    license: String,
    /// Why the work is in the public domain; required with `public-domain`.
    #[arg(long)]
    basis: Option<String>,
    /// Country codes where the public-domain claim holds; `*` for everywhere.
    #[arg(long = "jurisdiction")]
    jurisdictions: Vec<String>,
    /// Credit text the license requires.
    #[arg(long)]
    attribution: Option<String>,
    /// Title; the file name when not given.
    #[arg(long)]
    title: Option<String>,
    /// Path in the catalog; the file name when not given.
    #[arg(long)]
    path: Option<String>,
    /// MIME type; guessed from the file name when not given.
    #[arg(long = "type")]
    media_type: Option<String>,
  },
  /// Removes a file from a catalog this node publishes, with a signed tombstone.
  Unpublish {
    /// The file's ContentID, as 64 hexadecimal digits.
    content_id: String,
    /// The catalog.
    #[arg(long)]
    catalog: CatalogId,
    /// copyright, legal, error, superseded or other.
    #[arg(long, default_value = "other")]
    reason: String,
    /// Free text about the removal.
    #[arg(long)]
    note: Option<String>,
  },
}

#[derive(Subcommand)]
enum ConfigCommand {
  /// Prints the value in effect for each option and the scope that set it.
  Show {
    /// Shows the values in effect for this catalog.
    #[arg(long)]
    catalog: Option<CatalogId>,
  },
}

#[derive(Subcommand)]
enum CatalogCommand {
  /// Creates a catalog published from this node.
  Create {
    /// Name shown to people who browse or subscribe.
    #[arg(long)]
    name: String,
    /// Address for copyright complaints.
    #[arg(long)]
    contact: String,
    /// New file for the recovery key. Move it offline: it is the only way
    /// to take the catalog back if the owner key is lost or stolen.
    #[arg(long)]
    recovery_key_out: PathBuf,
  },
  /// Lists the catalogs this node knows.
  List,
  /// Lists the files of a catalog.
  Files {
    /// The catalog.
    catalog: CatalogId,
  },
}

fn main() -> ExitCode {
  let cli = Cli::parse();
  match run(cli) {
    Ok(()) => ExitCode::SUCCESS,
    Err(message) => {
      eprintln!("kimquy: {message}");
      ExitCode::FAILURE
    }
  }
}

fn home_path(variable: &str, default: &str) -> PathBuf {
  if let Some(path) = std::env::var_os(variable) {
    return PathBuf::from(path);
  }
  let home = std::env::var_os("HOME")
    .or_else(|| std::env::var_os("USERPROFILE"))
    .unwrap_or_default();
  PathBuf::from(home).join("Kimquy").join(default)
}

fn load_config(path: &Path) -> Result<NodeConfig, String> {
  match std::fs::read_to_string(path) {
    Ok(text) => NodeConfig::parse(&text).map_err(|e| format!("{}: {e}", path.display())),
    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(NodeConfig::default()),
    Err(e) => Err(format!("{}: {e}", path.display())),
  }
}

/// Opens the store for a command that changes it. Only one process may hold
/// the store, so a running node must be stopped first.
fn open_store(folder: &Path) -> Result<kimquy_store::Store, String> {
  kimquy_store::Store::open(folder).map_err(|e| {
    format!(
      "cannot open the store in {} ({e}); stop a running node first",
      folder.display()
    )
  })
}

fn run(cli: Cli) -> Result<(), String> {
  let store = cli
    .store
    .unwrap_or_else(|| home_path("KIMQUY_STORE", "store"));
  let config_path = cli
    .config
    .unwrap_or_else(|| home_path("KIMQUY_CONFIG", "kimquy.toml"));
  let error = |e: kimquy_node::NodeError| e.to_string();
  match cli.command {
    Command::Run { interval } => {
      let config = load_config(&config_path)?;
      let runtime = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
      runtime.block_on(async {
        let node = Node::start(&store, config).await.map_err(error)?;
        println!("node {}", hex(&node.network().public_key()));
        if let Ok(invite) = node.network().invite() {
          println!("invite {invite}");
        }
        let stop = async {
          let _ = tokio::signal::ctrl_c().await;
        };
        node
          .run_until(Duration::from_secs(interval.max(1)), stop)
          .await
          .map_err(error)
      })
    }
    Command::Config {
      command: ConfigCommand::Show { catalog },
    } => {
      let config = load_config(&config_path)?;
      let scope = catalog.map_or(Scope::Global, Scope::Catalog);
      for (name, value, origin) in config.show(scope).map_err(error)? {
        let origin = match origin {
          Origin::Default => "default",
          Origin::Global => "global",
          Origin::Catalog => "catalog",
        };
        println!("{name} = {value}  ({origin})");
      }
      Ok(())
    }
    Command::Catalog { command } => {
      let catalogs = Catalogs::open(&store).map_err(error)?;
      match command {
        CatalogCommand::Create {
          name,
          contact,
          recovery_key_out,
        } => {
          let id =
            kimquy_node::create_catalog(&store, &catalogs, &name, &contact, &recovery_key_out)
              .map_err(error)?;
          println!("{id}");
          eprintln!(
            "recovery key written to {}; move it offline",
            recovery_key_out.display()
          );
          Ok(())
        }
        CatalogCommand::List => {
          for id in catalogs.known().map_err(error)? {
            match catalogs.view(&id) {
              Ok(Some((verified, view))) => {
                println!(
                  "{id}  {}  (version {}, {} files)",
                  verified.header.name,
                  verified.header.seq,
                  view.len()
                );
              }
              Ok(None) => {}
              Err(e) => println!("{id}  (not synced: {e})"),
            }
          }
          Ok(())
        }
        CatalogCommand::Files { catalog } => {
          let (_, view) = catalogs
            .view(&catalog)
            .map_err(error)?
            .ok_or("this node does not know the catalog")?;
          for (key, visible) in view.iter() {
            let record = &visible.entry;
            println!(
              "{}  {}  {} bytes  {}  {}",
              hex(key),
              record.path,
              record.size,
              record.license.id(),
              record.title
            );
          }
          Ok(())
        }
      }
    }
    Command::Publish {
      file,
      catalog,
      license,
      basis,
      jurisdictions,
      attribution,
      title,
      path,
      media_type,
    } => {
      let license = parse_license(&license, basis, jurisdictions)?;
      let file_name = file
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("the file has no usable name")?
        .to_string();
      let info = FileInfo {
        path: path.unwrap_or_else(|| file_name.clone()),
        title: title.unwrap_or(file_name),
        media_type,
        license,
        attribution,
      };
      let catalogs = Catalogs::open(&store).map_err(error)?;
      let store_files = open_store(&store)?;
      let id = kimquy_node::publish_file(&store, &store_files, &catalogs, catalog, &file, info)
        .map_err(error)?;
      println!("{id}");
      Ok(())
    }
    Command::Unpublish {
      content_id,
      catalog,
      reason,
      note,
    } => {
      let content: ContentId = content_id.parse()?;
      let reason = match reason.as_str() {
        "copyright" => RemovalReason::Copyright,
        "legal" => RemovalReason::Legal,
        "error" => RemovalReason::Error,
        "superseded" => RemovalReason::Superseded,
        "other" => RemovalReason::Other,
        other => return Err(format!("unknown reason {other}")),
      };
      let catalogs = Catalogs::open(&store).map_err(error)?;
      kimquy_node::unpublish_file(&store, &catalogs, catalog, content, reason, note).map_err(error)
    }
  }
}

fn parse_license(
  id: &str,
  basis: Option<String>,
  jurisdictions: Vec<String>,
) -> Result<License, String> {
  Ok(match id {
    "public-domain" => {
      let basis = basis.ok_or("a public-domain license needs --basis")?;
      let jurisdictions = if jurisdictions.is_empty() {
        return Err(
          "a public-domain license needs --jurisdiction (a country code, or * for everywhere)"
            .into(),
        );
      } else if jurisdictions == ["*"] {
        Jurisdictions::everywhere()
      } else {
        Jurisdictions::countries(jurisdictions)
          .ok_or("jurisdictions are ISO 3166 codes such as US or VN")?
      };
      License::PublicDomain {
        basis,
        jurisdictions,
      }
    }
    "LicenseRef-own-work" => License::OwnWork,
    "unknown" => License::Unknown,
    spdx => License::Spdx(spdx.into()),
  })
}

fn hex(bytes: &[u8]) -> String {
  bytes.iter().map(|b| format!("{b:02x}")).collect()
}
