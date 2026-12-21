export type OptionValue = string | number | boolean | string[] | null

/** The kind of value an option takes, which decides how it is edited. */
export type OptionKind =
  "word" | "address" | "list" | "count" | "size" | "seconds" | "flag" | "path" | "proxy"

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
}

/** How a change of the configuration file took effect. */
export interface Changed {
  /** `live`: the running node uses it; `restarting`: the node restarts to use it; `restartNeeded`: the program that runs the node has to restart it. */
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
