//! The `kimquy` command.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, Subcommand};
use kimquy_catalog::{
  BlockEntry, CatalogId, CatalogKind, DirectoryEntry, Jurisdictions, License, PublisherParams,
  Record, RemovalReason, SourceRef,
};
use kimquy_content::ContentId;
use kimquy_erasure::CodingParams;
use kimquy_node::locate::Location;
use kimquy_node::{
  CatalogStatus, Catalogs, Commands, ControlClient, FileInfo, HolderStanding, Node, NodeConfig,
  Origin, Reply, Request, Scope,
};
use kimquy_search::{HitKind, Search, SearchIndex};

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
  /// Searches the catalogs this node follows. Queries never leave the machine.
  Search {
    /// Words to find; every word must match, accents and case are ignored.
    query: Vec<String>,
    /// Only this catalog.
    #[arg(long)]
    catalog: Option<CatalogId>,
    /// Only this license id, such as CC0-1.0 or public-domain.
    #[arg(long)]
    license: Option<String>,
    /// Only this language (BCP 47 tag).
    #[arg(long)]
    lang: Option<String>,
    /// Only this MIME type.
    #[arg(long = "type")]
    media_type: Option<String>,
    /// Search catalogs listed by directories instead of files.
    #[arg(long)]
    catalogs: bool,
    /// Most results.
    #[arg(long, default_value_t = 20)]
    limit: usize,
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
    /// An external source of the same file, as scheme=identifier, such as
    /// http=https://example.org/book.epub; repeat for several.
    #[arg(long = "source")]
    sources: Vec<String>,
  },
  /// Reads a file that a catalog this node keeps lists, from this node's
  /// store, other holders or the file's external sources, and checks it.
  Get {
    /// The file's ContentID, as 64 hexadecimal digits.
    content_id: String,
    /// Where to write it; must not exist.
    #[arg(long)]
    out: PathBuf,
  },
  /// Takes the files under a folder or drive that a catalog this node holds
  /// lists, without the network.
  Import {
    /// The folder.
    folder: PathBuf,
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
    /// Data and parity shards per group, such as 10+30.
    #[arg(long)]
    coding: Option<String>,
    /// Live shards per group below which holders rebuild the group.
    #[arg(long)]
    healing_threshold: Option<u16>,
  },
  /// Lists the catalogs this node knows.
  List,
  /// Lists the files of a catalog.
  Files {
    /// The catalog.
    catalog: CatalogId,
  },
  /// Shows a catalog's holders, where each is counted, and the files whose
  /// groups are below their durability target. Asks every holder about
  /// every file.
  Status {
    /// The catalog.
    catalog: CatalogId,
  },
}

fn print_status(status: &CatalogStatus) {
  let place = |l: &Location| {
    format!(
      "{} {}",
      l.country.as_deref().unwrap_or("-"),
      l.network.as_deref().unwrap_or("-")
    )
  };
  println!("holders: {}", status.holders.len());
  for h in &status.holders {
    let standing = match h.standing {
      HolderStanding::Proven => "proven",
      HolderStanding::Unproven => "not audited yet",
      HolderStanding::Lost => "lost",
    };
    println!(
      "  {}  {} bytes  counted {}  declared {}  {standing}{}",
      hex(&h.public_key),
      h.capacity,
      place(&h.counted),
      place(&h.declared),
      if h.answered { "" } else { "  no answer" }
    );
  }
  println!(
    "files: {}, below target: {}, layout unknown: {}",
    status.files, status.below_target, status.unknown
  );
  for f in &status.listed {
    let needs = if f.fewest_live < f.data {
      "  needs a source"
    } else {
      ""
    };
    println!(
      "  {}  {}  {} groups below target, fewest live {} of {}{needs}",
      f.content, f.path, f.below_target, f.fewest_live, f.target
    );
  }
  let unlisted = status
    .below_target
    .saturating_sub(status.listed.len() as u64);
  if unlisted > 0 {
    println!("  and {unlisted} more");
  }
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

/// Applies a change through the node running on the store folder, or
/// directly to the store when no node runs there.
fn change(folder: &Path, config: &Path, request: Request) -> Result<Reply, String> {
  let error = |e: kimquy_node::NodeError| e.to_string();
  match ControlClient::connect(folder).map_err(error)? {
    Some(node) => node.send(&request).map_err(error),
    None => Commands::open(folder, load_config(config)?)
      .and_then(|commands| commands.apply(request))
      .map_err(error),
  }
}

/// The node reads and writes request paths from its own working folder.
fn absolute(path: &Path) -> Result<PathBuf, String> {
  std::path::absolute(path).map_err(|e| format!("{}: {e}", path.display()))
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
    Command::Search {
      query,
      catalog,
      license,
      lang,
      media_type,
      catalogs,
      limit,
    } => {
      let index = SearchIndex::open_read_only(&store.join(kimquy_node::SEARCH_FOLDER))
        .map_err(|e| e.to_string())?;
      let search = Search {
        text: query.join(" "),
        catalog,
        license,
        language: lang,
        media_type,
        catalogs,
        limit,
        ..Search::default()
      };
      for hit in index.search(&search).map_err(|e| e.to_string())? {
        match hit.kind {
          HitKind::File { path, size, .. } => {
            println!(
              "{}  [{}]  {} bytes  {}  (catalog {})",
              hit.title, hit.license, size, path, hit.catalog
            )
          }
          HitKind::Catalog { catalog_id } => {
            println!("{}  [{}]  catalog {catalog_id}", hit.title, hit.license)
          }
        }
      }
      Ok(())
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
          coding,
          healing_threshold,
        } => {
          let coding = coding.as_deref().map(parse_coding).transpose()?;
          let request = Request::CreateCatalog {
            name,
            contact,
            defaults: PublisherParams {
              coding,
              healing_threshold,
              ..PublisherParams::default()
            },
            recovery_out: absolute(&recovery_key_out)?,
          };
          let Reply::Catalog(id) = change(&store, &config_path, request)? else {
            return Err("the node sent no catalog".into());
          };
          println!("{id}");
          eprintln!(
            "recovery key written to {}; move it offline",
            recovery_key_out.display()
          );
          Ok(())
        }
        CatalogCommand::List => {
          for id in catalogs.known().map_err(error)? {
            let Some(head) = catalogs.head(&id).map_err(error)? else {
              continue;
            };
            let header = match head.verify() {
              Ok((verified, _)) => verified.header,
              Err(e) => {
                println!("{id}  (does not verify: {e})");
                continue;
              }
            };
            let entries = match header.kind {
              CatalogKind::Content => catalogs
                .view::<Record>(&id)
                .map(|v| v.map(|(_, v)| (v.len(), "files"))),
              CatalogKind::Directory => catalogs
                .view::<DirectoryEntry>(&id)
                .map(|v| v.map(|(_, v)| (v.len(), "catalogs"))),
              CatalogKind::Blocklist => catalogs
                .view::<BlockEntry>(&id)
                .map(|v| v.map(|(_, v)| (v.len(), "blocked"))),
            };
            match entries {
              Ok(Some((count, what))) => println!(
                "{id}  {}  (version {}, {count} {what})",
                header.name, header.seq
              ),
              Ok(None) => {}
              Err(e) => println!(
                "{id}  {}  (version {}, not synced: {e})",
                header.name, header.seq
              ),
            }
          }
          Ok(())
        }
        CatalogCommand::Status { catalog } => {
          let status = match ControlClient::connect(&store).map_err(error)? {
            Some(node) => match node.send(&Request::Status { catalog }).map_err(error)? {
              Reply::Status(status) => status,
              _ => return Err("the node sent no status".into()),
            },
            None => {
              let config = load_config(&config_path)?;
              let runtime = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
              runtime.block_on(async {
                let node = Node::start(&store, config).await.map_err(error)?;
                node.upkeep().await.map_err(error)?;
                let status = node.status(catalog).await;
                node.shutdown().await.map_err(error)?;
                status.map_err(error)
              })?
            }
          };
          print_status(&status);
          Ok(())
        }
        CatalogCommand::Files { catalog } => {
          let (_, view) = catalogs
            .view::<Record>(&catalog)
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
      sources,
    } => {
      let license = parse_license(&license, basis, jurisdictions)?;
      let sources = sources
        .iter()
        .map(|s| {
          let (scheme, id) = s
            .split_once('=')
            .ok_or_else(|| format!("--source {s}: expected scheme=identifier"))?;
          Ok(SourceRef {
            scheme: scheme.into(),
            id: id.into(),
          })
        })
        .collect::<Result<Vec<_>, String>>()?;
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
        sources,
      };
      let request = Request::Publish {
        catalog,
        file: absolute(&file)?,
        info,
      };
      let Reply::Content(id) = change(&store, &config_path, request)? else {
        return Err("the node sent no ContentID".into());
      };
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
      let reason = RemovalReason::from_name(&reason).map_err(|e| e.to_string())?;
      change(
        &store,
        &config_path,
        Request::Unpublish {
          catalog,
          content,
          reason,
          note,
        },
      )
      .map(|_| ())
    }
    Command::Get { content_id, out } => {
      let content: ContentId = content_id.parse()?;
      let out = absolute(&out)?;
      let report = match ControlClient::connect(&store).map_err(error)? {
        Some(node) => match node.send(&Request::Read { content, out }).map_err(error)? {
          Reply::Read(report) => report,
          _ => return Err("the node sent no read report".into()),
        },
        None => {
          let config = load_config(&config_path)?;
          let runtime = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
          runtime.block_on(async {
            let node = Node::start(&store, config).await.map_err(error)?;
            let read = node.read(content, &out).await;
            node.shutdown().await.map_err(error)?;
            read.map_err(error)
          })?
        }
      };
      eprintln!(
        "{} shards from this node, {} from other holders, {} groups from sources",
        report.from_store, report.from_holders, report.from_sources
      );
      Ok(())
    }
    Command::Import { folder } => {
      let request = Request::Import {
        folder: absolute(&folder)?,
      };
      let Reply::Imported(imported) = change(&store, &config_path, request)? else {
        return Err("the node sent no import report".into());
      };
      println!(
        "imported {} of {} files hashed; {} left out because their layout differs",
        imported.imported, imported.hashed, imported.mismatched
      );
      Ok(())
    }
  }
}

fn parse_coding(text: &str) -> Result<CodingParams, String> {
  let invalid = || format!("--coding {text}: expected data+parity, such as 10+30");
  let (data, parity) = text.split_once('+').ok_or_else(invalid)?;
  let count = |n: &str| n.trim().parse::<usize>().map_err(|_| invalid());
  CodingParams::new(count(data)?, count(parity)?).map_err(|e| format!("--coding {text}: {e}"))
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
