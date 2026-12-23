import type { Route } from "@/services/node/node.type"

export type Flow = "reading" | "holding" | "serving" | "seeding"

/** A file on its way to or from the node. */
export interface FileTransfer {
  content: string
  flow: Flow
  /** Whether the node rebuilds pieces that holders lost. */
  healing: boolean
  /** The catalog that lists the file, with its path and size there. */
  catalog: string | null
  path: string | null
  size: number | null
  /** Progress; null where only the other side knows it. */
  groups: { done: number; all: number } | null
  received: number
  sent: number
  /** Bytes per second. */
  down: number
  up: number
  /** Seconds left. */
  left: number | null
  peers: number
  sources: string[]
}

export interface TransferPeer {
  /** Null for a BitTorrent peer. */
  publicKey: string | null
  route: Route | null
  country: string | null
  /** The program a BitTorrent peer runs. */
  client: string | null
  received: number
  sent: number
  down: number
  up: number
}

export interface TransferDetails {
  transfer: FileTransfer
  peers: TransferPeer[]
  /** Percent done of each run of groups, in the order of the file. */
  cells: number[]
}

/** What the page calls a transfer. */
export type TransferKind = "downloading" | "healing" | "serving" | "seeding"

export const kindOf = ({ flow, healing }: FileTransfer): TransferKind =>
  flow === "reading" || (flow === "holding" && !healing)
    ? "downloading"
    : flow === "holding"
      ? "healing"
      : flow
