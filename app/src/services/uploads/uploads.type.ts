import type { LicenseClaim } from "@/services/publishing/publishing.type"

/** A folder on the node's machine that files go to: `folder` below the publish folder at `path`, or below one that publishes nothing. */
export type FolderDestination =
  { publishFolder: { path: string; folder: string } } | { folder: { path: string; folder: string } }

/** Where files from this computer go. */
export type Destination = { catalog: { id: string; folder: string } } | FolderDestination

/** A file of this computer, with the path it gets below its destination. */
export interface Chosen {
  file: File
  path: string
}

/** Part of a file on its way to the node. */
export interface Piece {
  id: string
  /** How many bytes of the file are there already. */
  at: number
  data: Blob
  /** Called with how many bytes of the piece went out. */
  progress: (bytes: number) => void
  signal: AbortSignal
}

/** How many bytes of the file are there, or that the piece is more than what is on the way takes. */
export type Sent = number | "tooLarge"

/** Files that are whole on the node, for it to publish. */
export interface Arrivals {
  to: Destination
  claim?: LicenseClaim
  files: { id: string; name: string; size: number; title?: string }[]
  /** Whether they take the place of other files at their paths in a catalog. */
  replace?: boolean
  /** Names this try, so that one sent twice counts once. */
  attempt: string
}

/** What became of a file: published, in its folder, left out for the same one, or failed. */
export interface Arrived {
  content?: string
  /** The path of the same content, which the destination had already. */
  there?: string
  error?: string
}

/** What is at the path of a file: nothing, a file of the same size, or another. */
export type AtPath = "free" | "same" | "other"

/** What the person asked to send. */
export interface Order {
  to: Destination
  /** The name of the destination for people. */
  label: string
  claim?: LicenseClaim
  /** The title, for a single file. */
  title?: string
  /** Sends files too that a catalog has already, in place of those. */
  replace?: boolean
  files: Chosen[]
}

/** An order on its way, as the page shows it. */
export interface Upload {
  id: number
  label: string
  toFolder: boolean
  files: number
  bytes: number
  /** Files that are published, or in their folder. */
  done: number
  /** Files that were there already. */
  there: number
  /** Those of them that are at another path. */
  elsewhere: { path: string; at: string }[]
  /** Files that were not sent, since a different one is at their path. */
  kept: string[]
  /** Bytes that are on the node. */
  sent: number
  /** The files on their way, by path, with the share that is there. */
  active: Record<string, number>
  /** Whether the node does not answer; the sending goes on when it does. */
  away: boolean
  /** Whether the node publishes files that arrived. */
  publishing: boolean
  failed: { path: string; error: string }[]
  ended: boolean
}
