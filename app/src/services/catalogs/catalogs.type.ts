export interface ListedCatalog {
  id: string
  name: string
  description: string | null
  languages: string[]
  homepage: string | null
  directory: string
  followed: boolean
}

export interface StoredFile {
  content: string
  path: string
  license: string
  size: number
  held: "whole" | "pieces" | "no"
  pieces: number
}

export interface FilesPage {
  files: StoredFile[]
  next: string | null
}

/** A folder inside another, with all that is below it. */
export interface Subfolder {
  name: string
  files: number
  bytes: number
}

/** A page of what one folder of a catalog holds: its folders, then its files. */
export interface FolderPage {
  folders: Subfolder[]
  files: StoredFile[]
  /** What to pass over for the next page. */
  next: number | null
}

export type CatalogKind = "content" | "directory" | "blocklist"

/** A file for the node: its path on the node's machine, or what it holds in base64. */
export type GivenFile = string | { name: string; data: string }

export interface NewCatalog {
  kind: CatalogKind
  name: string
  contact: string
  /** New file for a new recovery key on the node's machine; the answer has the key when left out. */
  recoveryOut?: string
  /** A recovery key made before, to use in place of a new one. */
  recovery?: GivenFile
}

export interface Signer {
  key: string
  label: string
  owner: boolean
  thisNode: boolean
  published: boolean
}

/** What a catalog says about itself, and who publishes in it. */
export interface Details {
  name: string
  contact: string
  description: string | null
  homepage: string | null
  languages: string[]
  signers: Signer[]
  /** Whether this node holds the owner key. */
  owned: boolean
}

/** The files of a locked catalog that wait for approval. */
export interface WaitingFiles {
  /** Names the version of the catalog, so an approval covers what was shown. */
  version: string
  total: number
  /** The first of them. */
  files: {
    content: string
    path: string
    title: string
    license: string
    size: number
    /** Path of the file it is a new version of. */
    replaces: string | null
  }[]
}

/** A catalog a directory lists, or a file a blocklist blocks. */
export interface Entry {
  id: string
  /** The catalog's name, or the reason of the block. */
  name: string
  about: string | null
}

export type Reason = "copyright" | "legal" | "error" | "superseded" | "other"

/** New files on the node's machine for a request to own a catalog, and for the recovery key that comes with it. */
export interface OwnerRequestFiles {
  out?: string
  recoveryOut?: string
}

/** The key that asks for a catalog, and what the person takes with them, in base64. */
export interface OwnerRequest {
  key: string
  request: string
  /** The next recovery key, when no file was named for it. */
  recoveryKey: string | null
}

/** The calls that sign a change to a catalog, with their parameters. */
export interface SignedChanges {
  editCatalog: {
    catalog: string
    name?: string
    contact?: string
    description?: string
    homepage?: string
    languages?: string[]
  }
  addSigner: { catalog: string; key: string; label: string }
  revokeSigner: { catalog: string; key: string; discard: boolean }
  transferOwner: { catalog: string; request: GivenFile; key: string; recovery: GivenFile }
  recoverCatalog: { catalog: string; recovery: GivenFile; recoveryOut?: string }
  listCatalog: { directory: string; catalog: string; name?: string; description?: string }
  unlistCatalog: { directory: string; catalog: string }
  block: { blocklist: string; content: string; reason: Reason; note?: string }
  unblock: { blocklist: string; content: string }
  unpublishFile: { catalog: string; content: string; reason: Reason }
}
