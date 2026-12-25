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
  /** The catalogs it publishes that were short of holders when last checked. */
  weak: WeakCatalog[]
  /** The newest release, when it is newer than the node's program. */
  newerRelease: string | null
}

/** A catalog with too few holders, or with files that lost pieces. */
export interface WeakCatalog {
  catalog: string
  holders: number
  needed: number
  belowTarget: number
  /** Files that only an external source can rebuild. */
  needsSource: number
}

/** About where an address is, in degrees. The IP data guesses, and often names a large city nearby. */
export interface Place {
  city: string | null
  latitude: number
  longitude: number
}

/** A node, or a BitTorrent peer, on the map of the network. */
export interface MapNode {
  /** The public key of a node, or the IP address of a BitTorrent peer. */
  id: string
  route: Route | null
  country: string | null
  /** Null while the node has no city data, or it does not know the address. */
  place: Place | null
  /** Whether the node knows it in the DHT. */
  contact: boolean
  /** Files that go to or come from it at the moment. */
  files: number
  /** Bytes per second. */
  down: number
  up: number
}

/** What other nodes call themselves, by public key. Nobody checks it. */
export interface NodeNames {
  names: Record<string, string>
  /** Whether more nodes are still to be asked. */
  more: boolean
}

/** An invite or a DNS name the node joins the network through. */
export interface Seed {
  seed: string
  /** Built into the program, so it cannot be removed. */
  builtIn: boolean
  /** One for an invite; those that a name lists. */
  nodes: {
    publicKey: string
    route: Route | null
    country: string | null
    answered: boolean
  }[]
}

export interface NetworkMap {
  /** Where this node is; null without IP data or a direct address. */
  country: string | null
  place: Place | null
  /** Whether the node has the data to tell places by city. */
  cities: boolean
  nodes: MapNode[]
  /** Relays that files move through, with the country of the relay itself. */
  relays: { url: string; country: string | null; place: Place | null }[]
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

/** How a connection reaches a peer: straight to its IP address, or through a relay. */
export type Route = { address: string; relay: null } | { address: null; relay: string }

export interface Holder {
  publicKey: string
  thisNode: boolean
  space: number
  country: string | null
  network: string | null
  standing: "proven" | "unproven" | "lost"
  answered: boolean
  provenSince: number | null
  /** The country it says it is in, which a node behind a relay cannot prove. */
  declaredCountry: string | null
  /** How this node reaches it, while it does. */
  route: Route | null
}

export interface Files {
  count: number
  bytes: number
}

/** The files checked, by the live pieces of their weakest group. */
export interface Spread {
  /** As many as it should keep. */
  enough: Files
  /** Fewer. */
  below: Files
  /** Less than a quarter of the spare pieces it should have. */
  critical: Files
  /** Too few to rebuild it from the network. */
  lost: Files
  /** No holder told how the file is cut. */
  unknown: Files
}

export interface Status {
  holders: Holder[]
  files: number
  /** Files checked so far, a random sample until it is all of them. */
  checked: number
  piecesPerGroup: number
  belowTarget: number
  needsSource: number
  spread: Spread
  weakest: FileHealth | null
  /** Files below target, the weakest first. */
  listed: FileHealth[]
}
