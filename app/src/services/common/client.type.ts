import type {
  Details,
  Entry,
  FilesPage,
  FolderPage,
  GivenFile,
  ListedCatalog,
  NewCatalog,
  OwnerRequest,
  OwnerRequestFiles,
  SignedChanges,
  WaitingFiles,
} from "@/services/catalogs/catalogs.type"
import type { Keys } from "@/services/keys/keys.type"
import type {
  AppState,
  NetworkMap,
  NodeNames,
  Overview,
  Seed,
  Status,
} from "@/services/node/node.type"
import type {
  Changed,
  ConfigCheck,
  ConfigText,
  Option,
  OptionValue,
} from "@/services/options/options.type"
import type { Browsed, PathKind } from "@/services/paths/paths.type"
import type {
  Folder,
  FolderInside,
  LicenseDeclaration,
  NewFile,
  NewFolder,
} from "@/services/publishing/publishing.type"
import type { Hit, SearchQuery } from "@/services/search/search.type"
import type { FileTransfer, Flow, TransferDetails } from "@/services/transfers/transfers.type"
import type {
  Arrivals,
  Arrived,
  AtPath,
  Destination,
  Piece,
  Sent,
} from "@/services/uploads/uploads.type"

/** The answer to a signed change, with the next recovery key when that is for the person to keep. */
export interface Signed {
  signed: true
  recoveryKey?: string | null
}

type SignedCalls = {
  [M in keyof SignedChanges]: [SignedChanges[M], Signed]
}

/** Every call of kimquy-api, with its parameters and its answer. */
export interface Calls extends SignedCalls {
  state: [undefined, AppState]
  restart: [undefined, Changed]
  overview: [undefined, Overview]
  status: [{ catalog: string }, Status]
  networkMap: [undefined, NetworkMap]
  seeds: [undefined, Seed[]]
  names: [undefined, NodeNames]
  fileTransfers: [{ with?: string }, FileTransfer[]]
  fileTransfer: [{ content: string; flow: Flow }, TransferDetails | null]
  files: [{ catalog: string; after?: string }, FilesPage]
  catalogFolder: [{ catalog: string; path?: string; skip?: number }, FolderPage]
  listed: [undefined, ListedCatalog[]]
  search: [SearchQuery, Hit[]]
  options: [{ catalog?: string }, Option[]]
  setOptions: [{ catalog?: string; options: Record<string, OptionValue> }, Changed]
  checkOptions: [{ catalog?: string; options: Record<string, OptionValue> }, ConfigCheck]
  configText: [undefined, ConfigText]
  checkConfig: [{ text: string }, ConfigCheck]
  writeConfig: [{ text: string }, Changed]
  follow: [{ catalog: string; space: number }, Changed]
  unfollow: [{ catalog: string }, Changed]
  details: [{ catalog: string }, Details]
  entries: [{ catalog: string }, { total: number; entries: Entry[] }]
  signerKey: [{ catalog: string }, { key: string }]
  review: [{ catalog: string }, WaitingFiles]
  approve: [{ catalog: string; version: string; files?: string[] }, { approved: number }]
  requestOwner: [{ catalog: string } & OwnerRequestFiles, OwnerRequest]
  createCatalog: [NewCatalog, { id: string; recoveryKey: string | null }]
  publishFile: [NewFile, { content: string }]
  checkArrivals: [{ to: Destination; files: { name: string; size: number }[] }, AtPath[]]
  openUpload: [{ key: string; size: number }, { id: string; here: number }]
  dropUpload: [{ id: string }, unknown]
  finishUploads: [Arrivals, { job: string }]
  uploadJob: [{ job: string }, { files: Arrived[] | null }]
  folders: [undefined, Folder[]]
  keys: [undefined, Keys]
  checkRecoveryKey: [{ catalog: string; recovery: GivenFile }, { checked: true }]
  browse: [{ path?: string }, Browsed]
  folderInside: [{ folder: string; path: string }, FolderInside]
  declareLicense: [LicenseDeclaration, unknown]
  addFolder: [NewFolder, Changed]
  placeFolder: [{ path: string; into: string }, Changed]
  removeFolder: [{ path: string }, Changed]
}

export type Method = keyof Calls
export type Params<M extends Method> = Calls[M][0]
export type Answer<M extends Method> = Calls[M][1]

/** Where calls go: to the app's own process in the desktop app, through it to a node on another machine, or over HTTP to the node that served the page. */
export interface Client {
  /** Whether paths are on this computer, so file dialogs can pick them. */
  desktop: boolean
  /** The address of the remote node the desktop app shows; null for its own. */
  remote: string | null
  call<M extends Method>(method: M, params: Params<M>): Promise<Answer<M>>
  startNode(): Promise<void>
  openFile(content: string): Promise<void>
  /** Whether a file was written; the person may choose no place for it. */
  saveFile(content: string, name: string): Promise<boolean>
  /**
   * Asks for a path with the dialog of the system, which begins at `from`: a
   * path, or the name of a new file. Answers null when the person gives none.
   * The client has it only where paths are on this computer.
   */
  pick: ((kind: PathKind, from: string) => Promise<string | null>) | null
  /**
   * Saves a small file such as a key, in base64, on this computer, and tells
   * whether it did. The client has it only where the node runs elsewhere and
   * nobody on the way can read what it sends.
   */
  keep: ((name: string, data: string) => Promise<boolean>) | null
  /**
   * Sends a piece of a file from this computer to the node, and tells how much
   * of the file is there then.
   */
  send: (piece: Piece) => Promise<Sent>
  /** Calls `changed` when the node did something. Returns how to stop. */
  watch(changed: () => void): () => void
}
