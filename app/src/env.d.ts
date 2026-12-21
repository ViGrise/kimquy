/// <reference types="astro/client" />

interface ImportMetaEnv {
  /** Whether the pages show made-up answers, for work on them without a node. */
  readonly SAMPLE_DATA: boolean
}

interface ImportMeta {
  readonly env: ImportMetaEnv
}
