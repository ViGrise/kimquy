/** Whether the node lets a person open a shell of its machine from the web interface. */
export interface TerminalState {
  enabled: boolean
  /** The configuration file, on the node's machine. */
  config: string
}

/** How many characters fit in a terminal. */
export interface TerminalSize {
  columns: number
  rows: number
}

export type Refusal = "token" | "disabled" | "busy" | "failed"

/** Why a shell is over, or never began. */
export type ShellEnd =
  | { how: "ended"; code: number | null }
  | { how: "refused"; reason: Refusal; error: string }
  /** The connection broke; `started` tells whether a shell ran. */
  | { how: "broken"; started: boolean }

export interface ShellEvents {
  /** The node began the shell, a program such as `/bin/zsh`. */
  started: (shell: string) => void
  /** Bytes for the terminal, which calls `shown` once it has them on the page. */
  output: (bytes: Uint8Array, shown: () => void) => void
  /** Called once, unless the page closed the shell. */
  over: (end: ShellEnd) => void
}

/** A shell on the node's machine. */
export interface Shell {
  /** Sends what the person typed. */
  input: (text: string) => void
  /** Sends bytes, each a character of `bytes`. */
  bytes: (bytes: string) => void
  resize: (size: TerminalSize) => void
  /** Ends the shell and what it runs. */
  close: () => void
}

/** How a person reaches a shell of the node's machine: over a socket of this page, or in their browser. */
export type TerminalWay = { connect: () => WebSocket } | { browse: () => Promise<void> }
