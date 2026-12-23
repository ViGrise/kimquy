/** A folder of the node's machine whose files the person may manage. */
export interface FileRoot {
  path: string
  /** Where its files are published; null for a folder that only holds files. */
  publishes: {
    catalog: string
    /** The catalog's name, once it is known. */
    name: string | null
    /** The folder of the catalog its files go to; empty for the top folder. */
    into: string
    /** What the catalog does with a file that leaves the folder. */
    onDelete: "keep" | "unpublish"
  } | null
  /** Why the folder cannot be opened. */
  error: string | null
}

export interface FolderEntry {
  name: string
  /** When it changed, in Unix seconds. */
  changed: number | null
}

export interface FileEntry extends FolderEntry {
  size: number
  /** What the node serves from here for a catalog. */
  content: string | null
}

/** A page of what one folder holds, its folders first. */
export interface FileListing {
  folders: FolderEntry[]
  files: FileEntry[]
  /** Where the next page begins. */
  next: number | null
}

/** Everything below the measured files and folders. */
export interface Measured {
  files: number
  folders: number
  bytes: number
  /** Files that the node serves from there for a catalog. */
  published: number
}

/** A folder in one of the roots, by its path below the root. */
export interface FolderPlace {
  root: string
  folder: string
}

/** A file or folder that stayed as it was, and why. */
export interface NotDone {
  path: string
  error: string
}
