//! Command-line arguments and the help text they produce.

use std::net::SocketAddr;
use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};
use kimquy_catalog::{BlockChoice, CatalogId, CatalogKind, KeyId};

/// Kimquy, a data preservation network: keeps openly licensed and
/// public-domain content on many independent nodes.
#[derive(Parser)]
#[command(name = "kimquy", version)]
pub struct Cli {
  /// Store folder; `$KIMQUY_STORE`, or `~/kimquy/store`.
  #[arg(long, global = true)]
  pub store: Option<PathBuf>,
  /// Configuration file; `$KIMQUY_CONFIG`, or `~/kimquy/kimquy.toml`.
  #[arg(long, global = true)]
  pub config: Option<PathBuf>,
  #[command(subcommand)]
  pub command: Command,
}

/// How a program that keeps running writes its logs.
#[derive(Args)]
pub struct LogArgs {
  /// Log filter, such as "debug" or "kimquy=debug,iroh=info"; stands above
  /// log.level of the configuration file.
  #[arg(long, env = "RUST_LOG", hide_env_values = true)]
  pub log_level: Option<String>,
  /// How each event is written.
  #[arg(long, env = "KIMQUY_LOG_FORMAT", value_enum, default_value_t = LogFormat::Text)]
  pub log_format: LogFormat,
}

#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum LogFormat {
  /// A line for people.
  Text,
  /// A JSON object on a line.
  Json,
}

#[derive(Subcommand)]
pub enum Command {
  /// Runs the node until interrupted.
  Run {
    /// Seconds between upkeep rounds.
    #[arg(long, default_value_t = 600)]
    interval: u64,
    #[command(flatten)]
    log: LogArgs,
  },
  /// Searches the catalogs this node follows. Queries never leave the machine.
  Search(SearchArgs),
  /// Shows configuration options.
  Config {
    #[command(subcommand)]
    command: ConfigCommand,
  },
  /// Lists what the store keeps, and rebuilds its index.
  Store {
    #[command(subcommand)]
    command: StoreCommand,
  },
  /// Keeps every file of a followed catalog whole, as ordinary files under
  /// the store's files folder: sets storage.pin in the configuration file.
  Pin {
    /// The catalog, as 64 hexadecimal digits.
    catalog: CatalogId,
    /// Stops pinning: the node keeps only the shards placement assigns it.
    #[arg(long)]
    none: bool,
  },
  /// Reports on the publish folders the configuration file names.
  Folder {
    #[command(subcommand)]
    command: FolderCommand,
  },
  /// Creates and lists catalogs.
  Catalog {
    #[command(subcommand)]
    command: CatalogCommand,
  },
  /// Lets several nodes publish in one catalog, each with a key of its own.
  Signer {
    #[command(subcommand)]
    command: SignerCommand,
  },
  /// Changes which catalogs a directory of this node lists.
  Directory {
    #[command(subcommand)]
    command: DirectoryCommand,
  },
  /// Changes which files a blocklist of this node blocks.
  Blocklist {
    #[command(subcommand)]
    command: BlocklistCommand,
  },
  /// Publishes a file in a catalog this node publishes.
  Publish(PublishArgs),
  /// Reads a file that a catalog this node keeps lists, from this node's
  /// store, other holders or the file's external sources, and checks it.
  Get {
    /// The file's ContentID, as 64 hexadecimal digits.
    content_id: String,
    /// Where to write it; must not exist.
    #[arg(long)]
    out: PathBuf,
  },
  /// Writes the text of a PDF file, for the search index of a running node.
  #[command(hide = true)]
  PdfText {
    /// The PDF file.
    file: PathBuf,
    /// Where the text goes.
    out: PathBuf,
  },
  /// Runs a bridge: a pluggable transport server in front of a relay, for
  /// readers on networks that block the relay. Logs the line readers put
  /// in network.bridges, and runs until it is stopped.
  Bridge(BridgeArgs),
  /// Runs a relay of the Iroh release this program uses, for nodes that
  /// cannot reach each other directly. It serves plain HTTP, so a reverse
  /// proxy with HTTPS forwards its URL here. Runs until it is stopped.
  Relay(RelayArgs),
  /// Mounts the catalogs the running node holds on an empty folder, as
  /// read-only files fetched when they are read.
  Mount {
    /// The folder.
    folder: PathBuf,
  },
  /// Unmounts a folder that `kimquy mount` mounted.
  Unmount {
    /// The folder.
    folder: PathBuf,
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
pub enum StoreCommand {
  /// Lists the files of the content catalogs this node knows, with their
  /// license and size, and whether the store keeps them whole, as shards,
  /// or not at all.
  Ls {
    /// Only this catalog.
    #[arg(long)]
    catalog: Option<CatalogId>,
  },
  /// Rebuilds the store's index from the store folder, hashing every shard
  /// and whole file.
  Reindex,
}

#[derive(Subcommand)]
pub enum SignerCommand {
  /// Prints the KeyID with which this node publishes in a catalog that
  /// another node owns, and makes the key on first use. Send the KeyID to the
  /// owner; the key itself stays on this node.
  Key {
    /// The catalog, as 64 hexadecimal digits.
    catalog: CatalogId,
  },
  /// Lets the node with a KeyID publish in a catalog this node owns.
  Add {
    /// The catalog, as 64 hexadecimal digits.
    catalog: CatalogId,
    /// The KeyID that kimquy signer key prints on the other node.
    key: KeyId,
    /// Whose it is, such as a person, team or machine.
    #[arg(long)]
    label: String,
  },
  /// Stops a signer. What it published stays, unless --discard is given.
  Revoke {
    /// The catalog, as 64 hexadecimal digits.
    catalog: CatalogId,
    /// The signer's KeyID, as kimquy catalog show lists it.
    key: KeyId,
    /// Drops everything the signer published, such as after a theft of its
    /// key. Holders then delete the files no other signer lists.
    #[arg(long)]
    discard: bool,
  },
}

#[derive(Subcommand)]
pub enum DirectoryCommand {
  /// Lists a catalog, or changes what the directory says about it.
  Add {
    /// The directory, as 64 hexadecimal digits.
    directory: CatalogId,
    /// The catalog to list, as 64 hexadecimal digits.
    catalog: CatalogId,
    /// Its name; taken from the catalog when this node knows it.
    #[arg(long)]
    name: Option<String>,
    /// What it holds; taken from the catalog when this node knows it.
    #[arg(long)]
    description: Option<String>,
  },
  /// Takes a catalog off the directory.
  Remove {
    /// The directory, as 64 hexadecimal digits.
    directory: CatalogId,
    /// The listed catalog, as 64 hexadecimal digits.
    catalog: CatalogId,
  },
}

#[derive(Subcommand)]
pub enum BlocklistCommand {
  /// Blocks a file on every node that follows the blocklist.
  Add {
    /// The blocklist, as 64 hexadecimal digits.
    blocklist: CatalogId,
    /// The file's ContentID, as 64 hexadecimal digits.
    content_id: String,
    /// copyright, legal, error, superseded or other.
    #[arg(long, default_value = "other")]
    reason: String,
    /// Free text about the block, such as the complaint it answers.
    #[arg(long)]
    note: Option<String>,
  },
  /// Lifts the block of a file.
  Remove {
    /// The blocklist, as 64 hexadecimal digits.
    blocklist: CatalogId,
    /// The file's ContentID, as 64 hexadecimal digits.
    content_id: String,
  },
}

#[derive(Subcommand)]
pub enum FolderCommand {
  /// Shows, for each publish folder, its published files, the files pending
  /// a license, the files that left it, and those its next scan checks.
  Status,
  /// Declares the license of files and folders of a publish folder. The node
  /// keeps it in its store, so the folder holds your files alone, and it
  /// follows a file that is moved or renamed.
  License(FolderLicenseArgs),
}

/// Arguments of `kimquy folder license`.
#[derive(Args)]
pub struct FolderLicenseArgs {
  /// Files, or folders with every file under them, those added later too.
  #[arg(required = true)]
  pub paths: Vec<PathBuf>,
  /// License: an SPDX expression, `public-domain`, `LicenseRef-own-work` or `unknown`.
  #[arg(long, required_unless_present = "clear")]
  pub license: Option<String>,
  /// Why the work is in the public domain; required with `public-domain`.
  #[arg(long)]
  pub basis: Option<String>,
  /// Country codes where the public-domain claim holds; `*` for everywhere.
  #[arg(long = "jurisdiction")]
  pub jurisdictions: Vec<String>,
  /// Credit text the license requires.
  #[arg(long)]
  pub attribution: Option<String>,
  /// Title of the one file named; the file name when not given.
  #[arg(long)]
  pub title: Option<String>,
  /// Drops what was declared, so files follow the folder they are in.
  #[arg(long, conflicts_with_all = ["license", "basis", "jurisdictions", "attribution", "title"])]
  pub clear: bool,
  /// Drops what was declared for files and folders below the named folders.
  #[arg(long)]
  pub replace: bool,
}

#[derive(Subcommand)]
pub enum ConfigCommand {
  /// Prints the value in effect for each option and the scope that set it.
  Show {
    /// Shows the values in effect for this catalog.
    #[arg(long)]
    catalog: Option<CatalogId>,
    /// Shows the values in effect for this file, as 64 hexadecimal digits,
    /// with --catalog for the catalog that lists it.
    #[arg(long)]
    file: Option<String>,
  },
}

#[derive(Subcommand)]
pub enum CatalogCommand {
  /// Creates a catalog published from this node.
  Create {
    /// Name shown to people who browse or subscribe.
    #[arg(long)]
    name: String,
    /// Address for copyright complaints.
    #[arg(long)]
    contact: String,
    /// What it lists: content (files), directory (other catalogs) or
    /// blocklist (files its followers refuse).
    #[arg(long, default_value = "content")]
    kind: CatalogKind,
    /// New file for the recovery key. Move it offline: it is the only way
    /// to take the catalog back if the owner key is lost or stolen.
    #[arg(long, required_unless_present = "recovery_key")]
    recovery_key_out: Option<PathBuf>,
    /// The file of a recovery key made before, to use for this catalog too.
    /// Whoever has it can take every catalog it serves.
    #[arg(long, conflicts_with = "recovery_key_out")]
    recovery_key: Option<PathBuf>,
    /// Data and parity shards per group, such as 10+30.
    #[arg(long)]
    coding: Option<String>,
    /// Size of a full shard: auto, by the length of each file, or 1, 2, 4, 8
    /// or 16 MiB, such as "8 MiB".
    #[arg(long, value_parser = block_size)]
    block_size: Option<BlockChoice>,
    /// Live shards per group below which holders rebuild the group.
    #[arg(long)]
    healing_threshold: Option<u16>,
    /// Audits each holder receives a day, from all others together. More
    /// find a lost holder sooner and cost every holder traffic.
    #[arg(long)]
    audits_per_day: Option<u32>,
  },
  /// Shows a catalog's name, contact address, settings and signers.
  Show {
    /// The catalog, as 64 hexadecimal digits.
    catalog: CatalogId,
  },
  /// Changes what a catalog this node owns says about itself, and the
  /// settings of files published from now on. What is not given stays.
  Edit {
    /// The catalog, as 64 hexadecimal digits.
    catalog: CatalogId,
    /// Name shown to people who browse or subscribe.
    #[arg(long)]
    name: Option<String>,
    /// Address for copyright complaints.
    #[arg(long)]
    contact: Option<String>,
    /// What the catalog holds; "" removes it.
    #[arg(long)]
    description: Option<String>,
    /// Home page of the publisher; "" removes it.
    #[arg(long)]
    homepage: Option<String>,
    /// Main language of the content, such as vi or en; repeat it for more.
    #[arg(long = "language")]
    languages: Vec<String>,
    /// Data and parity shards per group, such as 10+30.
    #[arg(long)]
    coding: Option<String>,
    /// Size of a full shard: auto, by the length of each file, or 1, 2, 4, 8
    /// or 16 MiB, such as "8 MiB".
    #[arg(long, value_parser = block_size)]
    block_size: Option<BlockChoice>,
    /// Live shards per group below which holders rebuild the group.
    #[arg(long)]
    healing_threshold: Option<u16>,
    /// Audits each holder receives a day, from all others together.
    #[arg(long)]
    audits_per_day: Option<u32>,
  },
  /// Asks to own a catalog that another node owns. Writes a request to a file
  /// for its owner and prints the KeyID of this node's new key. Send the owner
  /// the file, and tell them the KeyID another way, such as by telephone.
  RequestOwner {
    /// The catalog, as 64 hexadecimal digits.
    catalog: CatalogId,
    /// New file for the request. It holds no secret.
    #[arg(long)]
    out: PathBuf,
    /// New file for the recovery key that counts once the catalog is yours.
    /// Move it offline.
    #[arg(long)]
    new_recovery_key_out: PathBuf,
  },
  /// Hands a catalog this node owns to the node that made a request with
  /// kimquy catalog request-owner. What it lists stays; this node can no
  /// longer publish in it. This spends the recovery key, and the new owner
  /// holds the next one.
  Transfer {
    /// The catalog, as 64 hexadecimal digits.
    catalog: CatalogId,
    /// The file of the request.
    #[arg(long)]
    to: PathBuf,
    /// The KeyID the new owner told you, as kimquy catalog request-owner
    /// printed it.
    #[arg(long)]
    key: KeyId,
    /// The file of the recovery key of the catalog.
    #[arg(long)]
    recovery_key: PathBuf,
  },
  /// Gives a catalog a new owner key on this node with its recovery key: after
  /// the old one was lost or stolen, or when people who could read it leave.
  /// The catalog continues from the version this node holds, with a new
  /// owner key on this node; what a stolen key signs after that version no
  /// longer counts. Its other signers stay.
  Recover {
    /// The catalog, as 64 hexadecimal digits.
    catalog: CatalogId,
    /// The file of the recovery key. It works once.
    #[arg(long)]
    recovery_key: PathBuf,
    /// New file for the next recovery key. Move it offline.
    #[arg(long)]
    new_recovery_key_out: PathBuf,
  },
  /// Lists the catalog keys on this node: what each may do, and whether a copy
  /// of the recovery key was checked.
  Keys,
  /// Checks that a file is the recovery key of a catalog this node has a key
  /// of. Show it the copy you keep away from this machine; the node then stops
  /// reminding you of the backup.
  CheckRecoveryKey {
    /// The catalog, as 64 hexadecimal digits.
    catalog: CatalogId,
    /// The file of the recovery key. The node reads it and keeps nothing of it.
    #[arg(long)]
    recovery_key: PathBuf,
  },
  /// Lists the catalogs this node knows, or with --directory the catalogs a
  /// directory lists.
  List {
    /// A directory this node follows.
    #[arg(long)]
    directory: Option<CatalogId>,
  },
  /// Lists the catalogs this node follows, and those its directories list,
  /// that have fewer holders than shards per group, most in need first.
  Needs,
  /// Follows a catalog: adds it to the configuration file with the space
  /// this node gives it. Asks for the space in a terminal when --quota is
  /// not given.
  Follow {
    /// The catalog, as 64 hexadecimal digits.
    catalog: CatalogId,
    /// Space for its shards, such as "5 GiB"; 0 reads and searches it
    /// without holding anything.
    #[arg(long)]
    quota: Option<String>,
  },
  /// Locks a followed catalog, which is how it starts: files it adds wait until
  /// you approve them. Sets updates.lock in the configuration file.
  Lock {
    /// The catalog, as 64 hexadecimal digits.
    catalog: CatalogId,
  },
  /// Lets a followed catalog add files without asking you.
  Unlock {
    /// The catalog, as 64 hexadecimal digits.
    catalog: CatalogId,
  },
  /// Lists the files of a locked catalog that wait for your approval.
  Review {
    /// The catalog, as 64 hexadecimal digits.
    catalog: CatalogId,
  },
  /// Approves the files of a locked catalog that wait, so this node holds and
  /// reads them.
  Approve {
    /// The catalog, as 64 hexadecimal digits.
    catalog: CatalogId,
    /// Only this file, by its ContentID; repeat it for more.
    #[arg(long = "file")]
    files: Vec<String>,
    /// The version kimquy catalog review printed. The command refuses when
    /// the catalog changed since.
    #[arg(long)]
    version: Option<String>,
  },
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

/// The arguments of `search`.
#[derive(Args)]
pub struct SearchArgs {
  /// Words to find; every word must match, accents and case are ignored.
  pub query: Vec<String>,
  /// Only this catalog.
  #[arg(long)]
  pub catalog: Option<CatalogId>,
  /// Only this license id, such as CC0-1.0 or public-domain.
  #[arg(long)]
  pub license: Option<String>,
  /// Only this language (BCP 47 tag).
  #[arg(long)]
  pub lang: Option<String>,
  /// Only this MIME type.
  #[arg(long = "type")]
  pub media_type: Option<String>,
  /// Search catalogs listed by directories instead of files.
  #[arg(long)]
  pub catalogs: bool,
  /// Most results.
  #[arg(long, default_value_t = 20)]
  pub limit: usize,
}

/// The arguments of `publish`.
#[derive(Args)]
pub struct PublishArgs {
  /// The file.
  pub file: PathBuf,
  /// The catalog, as 64 hexadecimal digits.
  #[arg(long)]
  pub catalog: CatalogId,
  /// License: an SPDX expression, `public-domain`, `LicenseRef-own-work` or `unknown`.
  #[arg(long, required_unless_present = "license_from")]
  pub license: Option<String>,
  /// Take the license, the title and the credit from the archive the file
  /// comes from: arxiv:<id>, gutenberg:<number> or commons:<file name>. This
  /// asks the archive over the Internet.
  #[arg(long, value_name = "ORIGIN", conflicts_with_all = ["license", "basis", "jurisdictions"])]
  pub license_from: Option<String>,
  /// Why the work is in the public domain; required with `public-domain`.
  #[arg(long)]
  pub basis: Option<String>,
  /// Country codes where the public-domain claim holds; `*` for everywhere.
  #[arg(long = "jurisdiction")]
  pub jurisdictions: Vec<String>,
  /// Credit text the license requires.
  #[arg(long)]
  pub attribution: Option<String>,
  /// Title; the file name when not given.
  #[arg(long)]
  pub title: Option<String>,
  /// Path in the catalog; the file name when not given.
  #[arg(long)]
  pub path: Option<String>,
  /// MIME type; guessed from the file name when not given.
  #[arg(long = "type")]
  pub media_type: Option<String>,
  /// An external source of the same file, as scheme=identifier, such as
  /// http=https://example.org/book.epub; repeat for several.
  #[arg(long = "source")]
  pub sources: Vec<String>,
}

/// Arguments of `kimquy relay`.
#[derive(Args)]
pub struct RelayArgs {
  /// The address and port it listens on.
  #[arg(long, default_value = "127.0.0.1:3340")]
  pub listen: SocketAddr,
  /// The HTTPS URL nodes reach it at and name in network.relays; repeat it
  /// for each name of the relay.
  #[arg(long = "url", required = true)]
  pub urls: Vec<String>,
  #[command(flatten)]
  pub log: LogArgs,
}

/// Arguments of `kimquy bridge`.
#[derive(Args)]
pub struct BridgeArgs {
  /// The transport server program, such as lyrebird.
  #[arg(long)]
  pub command: PathBuf,
  /// The transport the program speaks.
  #[arg(long, default_value = "obfs4")]
  pub transport: String,
  /// The address and port it listens on.
  #[arg(long, default_value = "0.0.0.0:443")]
  pub listen: SocketAddr,
  /// The address and port readers reach it at.
  #[arg(long)]
  pub public: SocketAddr,
  /// The URL of the relay it leads to.
  #[arg(long)]
  pub relay: String,
  /// Where the relay listens; looked up from its URL when left out.
  #[arg(long)]
  pub relay_addr: Option<SocketAddr>,
  #[command(flatten)]
  pub log: LogArgs,
}

fn block_size(text: &str) -> Result<BlockChoice, String> {
  kimquy_node::parse_block_size(text)
    .ok_or_else(|| format!("expected {}", kimquy_node::BLOCK_SIZES))
}
