// The answers of kimquy-api about the node. Sizes are in bytes, times in
// seconds since 1970.

export type NodeState =
  | { state: "starting" }
  | { state: "running"; external: boolean }
  | { state: "failed"; reason: string }

export interface AppState {
  node: NodeState
  store: string
  config: string
  version: string
}

export interface Catalog {
  id: string
  name: string
  kind: "content" | "directory" | "blocklist" | null
  entries: number
  quota: number
  used: number
  filesHeld: number
  /** Files that wait for approval, in a locked catalog. */
  waiting: number
  published: boolean
  followed: boolean
}

export interface Activity {
  time: number
  catalog: string | null
  event: "fetched" | "rebuilt" | "released" | "published" | "holdersLost" | "trouble" | "recovered"
  count: number | null
  text: string | null
}

export interface Overview {
  publicKey: string
  invite: string | null
  contacts: number
  /** Contacts the node's IP data places, by ISO 3166-1 alpha-2 country code. */
  contactCountries: Record<string, number>
  proven: number
  catalogs: Catalog[]
  activity: Activity[]
}

export interface FileHealth {
  content: string
  path: string
  /** Live pieces of the file's weakest group. */
  live: number
  /** Live pieces a group should keep. */
  target: number
  /** Pieces that rebuild a group. */
  needed: number
}

export interface Holder {
  publicKey: string
  thisNode: boolean
  space: number
  country: string | null
  network: string | null
  standing: "proven" | "unproven" | "lost"
  answered: boolean
  provenSince: number | null
}

export interface Status {
  holders: Holder[]
  files: number
  piecesPerGroup: number
  belowTarget: number
  needsSource: number
  unknown: number
  weakest: FileHealth | null
  listed: FileHealth[]
}
