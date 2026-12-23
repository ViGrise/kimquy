//! The calls an interface makes, as it writes them in JSON:
//! `{"method": "follow", "params": {"catalog": "…", "space": 1073741824}}`.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

/// One operation. Catalogs and files are named by their identifiers in
/// hexadecimal, sizes are in bytes and times in seconds since the Unix epoch.
#[derive(Debug, Clone, Deserialize)]
#[serde(
  tag = "method",
  content = "params",
  rename_all = "camelCase",
  rename_all_fields = "camelCase"
)]
pub enum Call {
  /// What the node is doing.
  State,
  /// Stops the node and starts it again with the configuration file as it
  /// is then.
  Restart,
  /// The node's catalogs, space and recent activity.
  Overview,
  /// The files on their way to and from the node.
  FileTransfers {
    /// Only those of this peer: the public key of a node, or an IP address.
    #[serde(default)]
    with: Option<String>,
  },
  /// The contacts of the node and the peers it transfers files with, with
  /// their countries and rates.
  NetworkMap,
  /// What the nodes this node knows call themselves. Asks a few of them.
  Names,
  /// The seeds the node joins through, and which answer. Asks each.
  Seeds,
  /// One of them, with its peers and progress; `null` once it ended.
  FileTransfer {
    /// The file.
    content: String,
    /// Why it moves: `reading`, `holding`, `serving` or `seeding`.
    flow: String,
  },
  /// A catalog's holders and durability. Asks every holder.
  Status {
    /// The catalog.
    catalog: String,
  },
  /// A page of a catalog's files.
  Files {
    /// The catalog.
    catalog: String,
    /// The last file of the page before.
    after: Option<String>,
  },
  /// A page of what one folder of a catalog holds.
  CatalogFolder {
    /// The catalog.
    catalog: String,
    /// The folder's path; the top folder when left out.
    #[serde(default)]
    path: String,
    /// Folders and files to pass over, as the page before says.
    #[serde(default)]
    skip: u64,
  },
  /// The catalogs that the followed directories list.
  Listed,
  /// Catalogs that have fewer holders than they need. Asks the network.
  Needs,
  /// Files or listed catalogs that match words.
  Search(SearchFor),
  /// Every option with its value in effect.
  Options {
    /// For this catalog; for the whole node when left out.
    catalog: Option<String>,
  },
  /// The text of the configuration file.
  ConfigText,
  /// Whether the node would accept `text` as its configuration file.
  CheckConfig {
    /// The whole file.
    text: String,
  },
  /// Replaces the configuration file with `text`, when the node accepts it.
  WriteConfig {
    /// The whole file.
    text: String,
  },
  /// Whether the node would accept these values, without setting them.
  CheckOptions {
    /// For this catalog; for the whole node when left out.
    catalog: Option<String>,
    /// Values by option name; `null` for the default.
    options: BTreeMap<String, Value>,
  },
  /// Changes options; `null` goes back to the default.
  SetOptions {
    /// For this catalog; for the whole node when left out.
    catalog: Option<String>,
    /// Values by option name.
    options: BTreeMap<String, Value>,
  },
  /// Follows a catalog.
  Follow {
    /// The catalog.
    catalog: String,
    /// Bytes to give it; 0 reads without holding.
    space: u64,
  },
  /// Stops following a catalog.
  Unfollow {
    /// The catalog.
    catalog: String,
  },
  /// The files of a locked catalog that wait for approval.
  Review {
    /// The catalog.
    catalog: String,
  },
  /// Approves the files of a locked catalog that wait.
  Approve {
    /// The catalog.
    catalog: String,
    /// The version the review named; refused when the catalog changed since.
    version: String,
    /// The files; all that wait when left out.
    #[serde(default)]
    files: Vec<String>,
  },
  /// Creates a catalog this node signs.
  CreateCatalog(NewCatalog),
  /// What a catalog says about itself, and who publishes in it.
  Details {
    /// The catalog.
    catalog: String,
  },
  /// What a directory or a blocklist lists.
  Entries {
    /// The directory or blocklist.
    catalog: String,
  },
  /// Changes what a catalog this node owns says about itself.
  EditCatalog(EditedCatalog),
  /// The key this node publishes with in a catalog, made on first use.
  SignerKey {
    /// The catalog.
    catalog: String,
  },
  /// Lets another node publish in a catalog this node owns.
  AddSigner {
    /// The catalog.
    catalog: String,
    /// The KeyID the other node shows.
    key: String,
    /// Whose it is.
    label: String,
  },
  /// Stops another node from publishing in a catalog this node owns.
  RevokeSigner {
    /// The catalog.
    catalog: String,
    /// The signer's KeyID.
    key: String,
    /// Whether what it published goes, too.
    #[serde(default)]
    discard: bool,
  },
  /// Asks to own a catalog that another node owns. Answers with the key that
  /// asks, for its owner to compare, with the request, and with the recovery
  /// key when no file is named for it.
  RequestOwner {
    /// The catalog.
    catalog: String,
    /// New file for the request, on the node's machine.
    #[serde(default)]
    out: Option<String>,
    /// New file for the next recovery key, on the node's machine.
    #[serde(default)]
    recovery_out: Option<String>,
  },
  /// Hands a catalog this node owns to the node that made a request.
  TransferOwner {
    /// The catalog.
    catalog: String,
    /// The request.
    request: GivenFile,
    /// The KeyID the new owner told.
    key: String,
    /// The recovery key.
    recovery: GivenFile,
  },
  /// Gives a catalog a new owner key on this node with its recovery key.
  /// Answers with the next recovery key when no file is named for it.
  RecoverCatalog {
    /// The catalog.
    catalog: String,
    /// The recovery key.
    recovery: GivenFile,
    /// New file for the next recovery key, on the node's machine.
    #[serde(default)]
    recovery_out: Option<String>,
  },
  /// The keys this node holds: its own, and those of catalogs.
  Keys,
  /// Checks that a file is the recovery key of a catalog this node has a key
  /// of, and remembers that somebody has it.
  CheckRecoveryKey {
    /// The catalog.
    catalog: String,
    /// The recovery key.
    recovery: GivenFile,
  },
  /// What a folder of the node's machine holds, to pick a path from.
  Browse {
    /// The folder, or a path in it; the home folder of the node's account when
    /// left out.
    #[serde(default)]
    path: Option<String>,
  },
  /// Whether the web interface opens a shell of the node's machine, and the
  /// configuration file that says so.
  Terminal,
  /// Lists a catalog in a directory this node signs.
  ListCatalog {
    /// The directory.
    directory: String,
    /// The catalog to list.
    catalog: String,
    /// Its name; needed when this node does not know the catalog.
    name: Option<String>,
    /// What it holds.
    description: Option<String>,
  },
  /// Takes a catalog off a directory this node signs.
  UnlistCatalog {
    /// The directory.
    directory: String,
    /// The listed catalog.
    catalog: String,
  },
  /// Blocks a file in a blocklist this node signs.
  Block {
    /// The blocklist.
    blocklist: String,
    /// The file.
    content: String,
    /// `copyright`, `legal`, `error`, `superseded` or `other`.
    reason: String,
    /// Free text about the block.
    note: Option<String>,
  },
  /// Lifts a block.
  Unblock {
    /// The blocklist.
    blocklist: String,
    /// The file.
    content: String,
  },
  /// Publishes one file.
  PublishFile(NewFile),
  /// Which files a sender need not send, since the destination has them: at
  /// most 1000 in one call.
  CheckArrivals {
    /// Where they would go.
    to: Destination,
    /// Their paths below it and their sizes.
    files: Vec<FileOnItsWay>,
  },
  /// Begins to take a file from another computer, or goes on with it. Its
  /// pieces go to `/api/uploads/{id}/{bytes that are here}`.
  OpenUpload {
    /// What the sender knows the file by: the same key goes on with the same
    /// file.
    key: String,
    /// Its size in bytes.
    size: u64,
  },
  /// Forgets a file that is not sent to its end.
  DropUpload {
    /// Its id.
    id: String,
  },
  /// Publishes files that arrived. It takes as long as the files are large,
  /// so it answers the id of a job at once.
  FinishUploads(Arrivals),
  /// What became of the files of a job, in the order they were given.
  UploadJob {
    /// The job.
    job: String,
  },
  /// Removes a file from a catalog this node signs.
  UnpublishFile {
    /// The catalog.
    catalog: String,
    /// The file.
    content: String,
    /// `copyright`, `legal`, `error`, `superseded` or `other`.
    reason: String,
  },
  /// The publish folders and what is in them.
  Folders,
  /// Publishes every file of a folder.
  AddFolder {
    /// The folder, on the node's machine.
    path: String,
    /// The catalog, which this node signs.
    catalog: String,
    /// License of files that name none.
    claim: Option<LicenseClaim>,
    /// The folder of the catalog the files go to; the top folder when left
    /// out.
    #[serde(default)]
    into: String,
  },
  /// Changes the folder of the catalog that the files of a publish folder go
  /// to.
  PlaceFolder {
    /// The publish folder.
    path: String,
    /// The folder of the catalog; empty for the top folder.
    into: String,
  },
  /// What a folder of a publish folder holds, with the license of each file.
  FolderInside {
    /// The publish folder.
    folder: String,
    /// The path inside it; all of it when left out.
    #[serde(default)]
    path: String,
  },
  /// Declares the license of files and folders of a publish folder.
  DeclareLicense {
    /// The publish folder.
    folder: String,
    /// Paths inside it; an empty one is all of it.
    paths: Vec<String>,
    /// The license; when left out, what was declared is dropped.
    claim: Option<LicenseClaim>,
    /// Whether files and folders below the named folders lose what was
    /// declared for them.
    #[serde(default)]
    replace: bool,
  },
  /// The folders whose files the interface shows and changes, called roots:
  /// the publish folders, and those of `files.folders`.
  FileRoots,
  /// What a folder below a root holds, one page at a time.
  ListFiles {
    /// The root.
    root: String,
    /// The path below it, with `/` between names; the root when left out.
    #[serde(default)]
    path: String,
    /// Folders and files to pass over: `next` of the page before.
    #[serde(default)]
    skip: u64,
  },
  /// Makes a folder below a root.
  MakeFolder {
    /// The root.
    root: String,
    /// The path of the folder below it.
    path: String,
  },
  /// Gives a file or folder another name.
  RenameFile {
    /// The root.
    root: String,
    /// Its path below the root.
    path: String,
    /// The new name.
    name: String,
  },
  /// How much is in files and folders, with everything below them.
  MeasureFiles {
    /// The root.
    root: String,
    /// Their paths below it.
    paths: Vec<String>,
  },
  /// Moves files and folders. It may copy them to another drive, so it
  /// answers the id of a job at once.
  MoveFiles {
    /// The root.
    root: String,
    /// Their paths below it.
    paths: Vec<String>,
    /// Where they go.
    to: FolderBelow,
    /// What the sender calls this try; see [`Arrivals::attempt`].
    attempt: String,
  },
  /// Deletes files and folders for good, as a job.
  DeleteFiles {
    /// The root.
    root: String,
    /// Their paths below it.
    paths: Vec<String>,
    /// What the sender calls this try; see [`Arrivals::attempt`].
    attempt: String,
  },
  /// Stops publishing from a folder. What it published stays.
  RemoveFolder {
    /// The folder.
    path: String,
  },
}

/// A folder below a root.
#[derive(Debug, Clone, Deserialize)]
pub struct FolderBelow {
  /// The root.
  pub root: String,
  /// The path below it; the root when left out.
  #[serde(default)]
  pub folder: String,
}

/// Words and filters of a search.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchFor {
  /// The words.
  pub text: String,
  /// Only this catalog.
  pub catalog: Option<String>,
  /// Only this license id.
  pub license: Option<String>,
  /// Only this MIME type.
  pub media_type: Option<String>,
  /// Listed catalogs instead of files.
  #[serde(default)]
  pub catalogs: bool,
}

fn content() -> String {
  "content".into()
}

/// A catalog to create.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewCatalog {
  /// `content`, `directory` or `blocklist`.
  #[serde(default = "content")]
  pub kind: String,
  /// Name shown to others.
  pub name: String,
  /// Address for copyright complaints.
  pub contact: String,
  /// New file for a recovery key that the node makes, on its machine. The
  /// answer carries the key when neither this nor `recovery` is there.
  #[serde(default)]
  pub recovery_out: Option<String>,
  /// A recovery key made before, to use for this catalog too.
  #[serde(default)]
  pub recovery: Option<GivenFile>,
}

/// A file that a person gives to the node.
#[derive(Clone, Deserialize)]
#[serde(untagged)]
pub enum GivenFile {
  /// Its path on the node's machine.
  Path(String),
  /// What it holds, from the person's own machine.
  Content {
    /// In base64.
    data: String,
  },
}

impl std::fmt::Debug for GivenFile {
  /// Leaves the content out, which may be a secret key.
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      Self::Path(path) => f.debug_tuple("Path").field(path).finish(),
      Self::Content { data } => write!(f, "Content({} characters)", data.len()),
    }
  }
}

/// What to change in a catalog; what is left out stays.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditedCatalog {
  /// The catalog.
  pub catalog: String,
  /// Name shown to others.
  pub name: Option<String>,
  /// Address for copyright complaints.
  pub contact: Option<String>,
  /// What the catalog holds; empty for none.
  pub description: Option<String>,
  /// Home page of the publisher; empty for none.
  pub homepage: Option<String>,
  /// Main languages, as BCP 47 tags.
  pub languages: Option<Vec<String>>,
}

/// A license and what it needs to be true.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LicenseClaim {
  /// The license id.
  pub license: String,
  /// Why a public-domain work is in the public domain.
  pub basis: Option<String>,
  /// Country codes where a public-domain claim holds, or `*`.
  #[serde(default)]
  pub jurisdictions: Vec<String>,
  /// Credit the license asks for.
  pub attribution: Option<String>,
}

/// A file that a sender has.
#[derive(Debug, Clone, Deserialize)]
pub struct FileOnItsWay {
  /// Its path below the destination, with `/` between names.
  pub name: String,
  /// Its size in bytes.
  pub size: u64,
}

/// Files that arrived, and where they go.
#[derive(Debug, Clone, Deserialize)]
pub struct Arrivals {
  /// Where they go.
  pub to: Destination,
  /// Their license; a publish folder has one for files without, and other
  /// folders take none.
  pub claim: Option<LicenseClaim>,
  /// The files.
  pub files: Vec<ArrivedFile>,
  /// Whether they take the place of other files at their paths in a catalog.
  /// Files in a folder are never replaced.
  #[serde(default)]
  pub replace: bool,
  /// What the sender calls this try, such as a random word. The same try sent
  /// twice, after an answer was lost, is one job.
  pub attempt: String,
}

/// Where files from another computer go.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Destination {
  /// A catalog that this node signs, which keeps a copy in the store.
  Catalog {
    /// The catalog.
    id: String,
    /// The folder in it; empty for the top folder.
    #[serde(default)]
    folder: String,
  },
  /// A publish folder on the node's machine.
  PublishFolder {
    /// The publish folder.
    path: String,
    /// The folder inside it; empty for the publish folder.
    #[serde(default)]
    folder: String,
  },
  /// A folder of `files.folders`, whose files have no license.
  Folder {
    /// The folder.
    path: String,
    /// The folder below it; empty for the folder itself.
    #[serde(default)]
    folder: String,
  },
}

/// One file that arrived.
#[derive(Debug, Clone, Deserialize)]
pub struct ArrivedFile {
  /// Its id.
  pub id: String,
  /// Its path below the destination, with `/` between names.
  pub name: String,
  /// Its size in bytes.
  pub size: u64,
  /// Its title; the file name when left out.
  pub title: Option<String>,
}

/// A file to publish.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewFile {
  /// The catalog, which this node signs.
  pub catalog: String,
  /// The file, on the node's machine.
  pub file: String,
  /// The folder it goes to in the catalog, with `/` between names; the top
  /// folder when left out.
  #[serde(default)]
  pub folder: String,
  /// Its title; the file name when left out.
  pub title: Option<String>,
  /// Its license.
  #[serde(flatten)]
  pub claim: LicenseClaim,
}
