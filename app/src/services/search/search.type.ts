export type Hit =
  | {
      kind: "file"
      catalog: string
      content: string
      title: string
      path: string
      license: string
      mediaType: string
      size: number
    }
  | { kind: "catalog"; catalog: string; id: string; title: string }

export interface SearchQuery {
  text: string
  catalog?: string
  license?: string
  mediaType?: string
  catalogs?: boolean
}
