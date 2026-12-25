import type { Subfolder } from "@/services/catalogs/catalogs.type"
import type { Spread } from "@/services/node/node.type"

/** The files of a catalog that guests may download. */
export type GuestDownloads = "none" | "whole" | "all"

export interface GuestCatalog {
  id: string
  name: string
  description: string | null
  contact: string
  homepage: string | null
  languages: string[]
  files: number
  bytes: number
  downloads: GuestDownloads
}

export interface GuestFile {
  catalog: string
  content: string
  path: string
  title: string
  license: string
  /** Credit the license asks to show. */
  attribution: string | null
  size: number
  /** Whether a guest may download it. */
  offered: boolean
}

export interface GuestFolderPage {
  folders: Subfolder[]
  files: GuestFile[]
  next: number | null
}

export interface GuestHealth {
  holders: number
  piecesPerGroup: number
  checked: number
  spread: Spread
}

/** What the operator shows of the node itself; what is not shown is null. */
export interface GuestNode {
  about: { publicKey: string; version: string; used: number; contacts: number } | null
  /** Where the nodes it knows are, by country alone. */
  map: {
    country: string | null
    countries: Record<string, number>
    /** Nodes it knows whose country it does not know. */
    unplaced: number
  } | null
  invite: string | null
}

/** Every call of a guest, with its parameters and its answer. */
export interface GuestCalls {
  catalogs: [undefined, GuestCatalog[]]
  node: [undefined, GuestNode]
  health: [{ catalog: string }, GuestHealth | null]
  catalogFolder: [{ catalog: string; path: string; skip: number }, GuestFolderPage]
  search: [{ text: string; catalog?: string }, GuestFile[]]
}

/** The page of a node for guests, who hold no access token. */
export interface GuestClient {
  /** What the node calls itself. */
  name: string | null
  /** Whether there is a page about the node itself. */
  showsNode: boolean
  call<M extends keyof GuestCalls>(method: M, params: GuestCalls[M][0]): Promise<GuestCalls[M][1]>
  /** Where a file is downloaded from. */
  address(file: GuestFile): string
  /** Calls `changed` when guests may see something else. Returns how to stop. */
  watch(changed: () => void): () => void
}
