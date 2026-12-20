// The answers of kimquy-api. Sizes are in bytes, times in seconds since 1970.

export type NodeState =
  | { state: 'starting' }
  | { state: 'running'; external: boolean }
  | { state: 'failed'; reason: string };

export interface AppState {
  node: NodeState;
  store: string;
  config: string;
  version: string;
}

export interface Catalog {
  id: string;
  name: string;
  kind: 'content' | 'directory' | 'blocklist' | null;
  entries: number;
  quota: number;
  used: number;
  filesHeld: number;
  published: boolean;
  followed: boolean;
}

export interface Activity {
  time: number;
  catalog: string | null;
  event: 'fetched' | 'rebuilt' | 'released' | 'published' | 'holdersLost' | 'trouble' | 'recovered';
  count: number | null;
  text: string | null;
}

export interface Overview {
  publicKey: string;
  invite: string | null;
  contacts: number;
  proven: number;
  catalogs: Catalog[];
  activity: Activity[];
}

export interface FileHealth {
  content: string;
  path: string;
  /** Live pieces of the file's weakest group. */
  live: number;
  /** Live pieces a group should keep. */
  target: number;
  /** Pieces that rebuild a group. */
  needed: number;
}

export interface Holder {
  publicKey: string;
  thisNode: boolean;
  space: number;
  country: string | null;
  network: string | null;
  standing: 'proven' | 'unproven' | 'lost';
  answered: boolean;
  provenSince: number | null;
}

export interface Status {
  holders: Holder[];
  files: number;
  piecesPerGroup: number;
  belowTarget: number;
  needsSource: number;
  unknown: number;
  weakest: FileHealth | null;
  listed: FileHealth[];
}

export interface StoredFile {
  content: string;
  path: string;
  license: string;
  size: number;
  held: 'whole' | 'pieces' | 'no';
  pieces: number;
}

export interface ListedCatalog {
  id: string;
  name: string;
  description: string | null;
  languages: string[];
  homepage: string | null;
  directory: string;
  followed: boolean;
}

export type Hit =
  | {
      kind: 'file';
      catalog: string;
      content: string;
      title: string;
      path: string;
      license: string;
      mediaType: string;
      size: number;
    }
  | { kind: 'catalog'; catalog: string; id: string; title: string };

export type OptionValue = string | number | boolean | string[] | null;

/** The kind of value an option takes, which decides how it is edited. */
export type OptionKind =
  'word' | 'address' | 'list' | 'count' | 'size' | 'seconds' | 'flag' | 'path' | 'proxy';

export interface Option {
  name: string;
  value: OptionValue;
  origin: 'default' | 'node' | 'catalog' | 'file';
  kind: OptionKind;
  /** The values a `word` option takes. */
  choices: string[];
  /** What the option is for. */
  about: string | null;
  /** Its value when nothing sets it. */
  default: OptionValue;
}

export interface Names {
  total: number;
  first: string[];
}

export interface Folder {
  path: string;
  catalog: string;
  error: string | null;
  published: number;
  waiting: Names;
  pending: Names;
  left: Names;
  skipped: Names;
}

export interface Changed {
  /** The node runs in another program and has to be restarted there. */
  restartNeeded: boolean;
}

/** Every call, with its parameters and its answer. */
export interface Calls {
  state: [undefined, AppState];
  overview: [undefined, Overview];
  status: [{ catalog: string }, Status];
  files: [{ catalog: string; after?: string }, { files: StoredFile[]; next: string | null }];
  listed: [undefined, ListedCatalog[]];
  search: [
    { text: string; catalog?: string; license?: string; mediaType?: string; catalogs?: boolean },
    Hit[],
  ];
  options: [{ catalog?: string }, Option[]];
  setOptions: [{ catalog?: string; options: Record<string, OptionValue> }, Changed];
  configText: [undefined, { path: string; text: string }];
  checkConfig: [{ text: string }, { ok: boolean; error: string | null }];
  writeConfig: [{ text: string }, Changed];
  follow: [{ catalog: string; space: number }, Changed];
  unfollow: [{ catalog: string }, Changed];
  createCatalog: [{ name: string; contact: string; recoveryOut: string }, { id: string }];
  publishFile: [
    {
      catalog: string;
      file: string;
      title?: string;
      license: string;
      basis?: string;
      jurisdictions?: string[];
      attribution?: string;
    },
    { content: string },
  ];
  folders: [undefined, Folder[]];
  addFolder: [{ path: string; catalog: string; license?: string }, Changed];
  removeFolder: [{ path: string }, Changed];
}
