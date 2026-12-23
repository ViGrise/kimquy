/** What the key of this node may do in a catalog. */
export type KeyRole = "owner" | "signer" | "asking" | "unused"

/** The recovery key of a catalog this node owns. */
export interface RecoveryKey {
  key: string
  /** The file the node wrote it to, while that is still there. */
  file: string | null
  /** When somebody last showed the node a copy of it, in seconds since the Unix epoch. */
  checked: number | null
}

export interface CatalogKey {
  id: string
  name: string
  role: KeyRole
  key: string
  /** The folder of the key on the node's machine. */
  folder: string
  recovery: RecoveryKey | null
}

export interface Keys {
  /** The file of the node's own key. */
  nodeKey: string
  catalogs: CatalogKey[]
}
