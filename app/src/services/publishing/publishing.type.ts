export interface Names {
  total: number
  first: string[]
}

export interface Folder {
  path: string
  catalog: string
  /** The folder of the catalog its files go to; empty for the top folder. */
  into: string
  error: string | null
  published: number
  waiting: Names
  pending: Names
  left: Names
  skipped: Names
}

/** A license and what it needs to be true. */
export interface LicenseClaim {
  license: string
  basis?: string
  jurisdictions?: string[]
  attribution?: string
}

export interface NewFile extends LicenseClaim {
  catalog: string
  file: string
  /** The folder it goes to in the catalog; the top folder when left out. */
  folder?: string
  title?: string
}

export interface NewFolder {
  path: string
  catalog: string
  claim?: LicenseClaim
  into?: string
}

/** A folder inside a publish folder, with all that is below it. */
export interface InnerFolder {
  name: string
  /** The license declared for it. */
  license: string | null
  files: number
  /** How many of those wait for a license. */
  pending: number
  /** How many have a declaration that counts more than the folder's. */
  own: number
}

export interface FolderFile {
  name: string
  /** `null` while it waits for one. */
  license: string | null
  /** What gives it the license. */
  by: "sidecar" | "file" | "folder" | "publishFolder"
  /** The folder that gives it, by its path in the publish folder. */
  folder: string | null
}

/** What one folder of a publish folder holds. */
export interface FolderInside {
  license: string | null
  folders: InnerFolder[]
  files: FolderFile[]
  own: number
  /** Folders and files that are left out. */
  more: number
}

export interface LicenseDeclaration {
  /** The publish folder. */
  folder: string
  /** Paths inside it; an empty one is all of it. */
  paths: string[]
  /** Without one, what was declared is dropped. */
  claim?: LicenseClaim
  /** Whether what is below the named folders loses its own declarations. */
  replace?: boolean
}
