export interface Names {
  total: number
  first: string[]
}

export interface Folder {
  path: string
  catalog: string
  error: string | null
  published: number
  waiting: Names
  pending: Names
  left: Names
  skipped: Names
}

export interface NewFile {
  catalog: string
  file: string
  title?: string
  license: string
  basis?: string
  jurisdictions?: string[]
  attribution?: string
}

export interface NewFolder {
  path: string
  catalog: string
  license?: string
}
