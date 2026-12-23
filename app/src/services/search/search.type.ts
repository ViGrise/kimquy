export interface FileHit {
  kind: "file"
  catalog: string
  content: string
  title: string
  path: string
  license: string
  mediaType: string
  size: number
}

export type Hit = FileHit | { kind: "catalog"; catalog: string; id: string; title: string }

export interface SearchQuery {
  text: string
  catalog?: string
  license?: string
  mediaType?: string
  catalogs?: boolean
}
