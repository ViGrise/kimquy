export interface ListedCatalog {
  id: string
  name: string
  description: string | null
  languages: string[]
  homepage: string | null
  directory: string
  followed: boolean
}

export interface StoredFile {
  content: string
  path: string
  license: string
  size: number
  held: "whole" | "pieces" | "no"
  pieces: number
}

export interface FilesPage {
  files: StoredFile[]
  next: string | null
}

export interface NewCatalog {
  name: string
  contact: string
  recoveryOut: string
}
