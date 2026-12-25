export type OptionValue = string | number | boolean | string[] | null

/** The kind of value an option takes, which decides how it is edited. */
export type OptionKind =
  | "word"
  | "text"
  | "address"
  | "list"
  | "count"
  | "size"
  | "seconds"
  | "flag"
  | "file"
  | "folder"
  | "proxy"
  | "url"

export interface Option {
  name: string
  value: OptionValue
  origin: "default" | "node" | "catalog" | "file"
  kind: OptionKind
  /** The values a `word` option takes. */
  choices: string[]
  /** What the option is for. */
  about: string | null
  /** Its value when nothing sets it. */
  default: OptionValue
  /** Whether a running node takes a changed value at once. */
  live: boolean
  /** Why the node refuses an on-off option turned the other way; null when it may be. */
  blocked: string | null
  /** Whether only the configuration file on the node's machine changes it. */
  onMachine?: boolean
}

/** How a change of the configuration file took effect. */
export interface Changed {
  /** `live`: the running node uses it; `restarting`: the node starts with it; `restartNeeded`: it waits until the node is restarted. */
  effect: "live" | "restarting" | "restartNeeded"
  /** The changed options that wait for a restart. */
  restart: string[]
}

export interface ConfigText {
  path: string
  text: string
}

export interface ConfigCheck {
  ok: boolean
  error: string | null
}
