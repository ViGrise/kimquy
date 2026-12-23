/** What a path leads to: a file or folder that is there, or a file to write. */
export type PathKind = "file" | "folder" | "new"

export interface PathEntry {
  name: string
  path: string
}

/** What a folder of the node's machine holds. */
export interface Browsed {
  path: string
  parent: string | null
  /** What stands between two names in a path on that machine. */
  separator: string
  folders: PathEntry[]
  files: PathEntry[]
  /** Whether the folder holds more than is shown. */
  more: boolean
}
