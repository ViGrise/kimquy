// The protocol of `/api/terminal`: the token opens a shell, and bytes go both
// ways after that, with sizes and the end of the shell as JSON.
import type { Client } from "@/services/common/client.type"
import type {
  Refusal,
  Shell,
  ShellEnd,
  ShellEvents,
  TerminalSize,
  TerminalState,
} from "./terminal.type"

export const getTerminal = (client: Client): Promise<TerminalState> =>
  client.call("terminal", undefined)

/** What the node says beside the output of the shell. */
interface Said {
  started?: { shell: string }
  ended?: { code: number | null }
  error?: string
  reason?: Refusal
}

/** Reads what the node said; text that is no JSON came from something on the way. */
function read(text: string): Said {
  try {
    return (JSON.parse(text) as Said | null) ?? {}
  } catch {
    return {}
  }
}

const same = (a: TerminalSize, b: TerminalSize) => a.columns === b.columns && a.rows === b.rows

/** Asks for a shell over `socket`, which is not open yet, with the access token. */
export function openShell(
  socket: WebSocket,
  token: string,
  first: TerminalSize,
  { started, output, over }: ShellEvents,
): Shell {
  let size = first
  let runs = false
  let closed = false
  const finish = (end: ShellEnd) => {
    if (closed) return
    closed = true
    socket.close()
    over(end)
  }
  const say = (message: string | Uint8Array<ArrayBuffer>) => {
    if (runs && !closed) socket.send(message)
  }

  socket.binaryType = "arraybuffer"
  socket.onopen = () => {
    if (!closed) socket.send(JSON.stringify({ token, ...first }))
  }
  socket.onmessage = ({ data }: MessageEvent<string | ArrayBuffer>) => {
    if (closed) return
    if (typeof data !== "string") {
      // The node waits with more while the page is behind.
      const shown = () => say(JSON.stringify({ shown: data.byteLength }))
      return output(new Uint8Array(data), shown)
    }
    const said = read(data)
    if (said.started) {
      runs = true
      // The window may have changed while the node opened the shell.
      if (!same(size, first)) say(JSON.stringify({ resize: size }))
      started(said.started.shell)
    } else if (said.ended) {
      finish({ how: "ended", code: said.ended.code })
    } else if (said.error !== undefined) {
      finish({ how: "refused", reason: said.reason ?? "failed", error: said.error })
    }
  }
  socket.onclose = () => finish({ how: "broken", started: runs })

  return {
    input: (text) => say(new TextEncoder().encode(text)),
    bytes: (bytes) => say(Uint8Array.from(bytes, (byte) => byte.charCodeAt(0))),
    resize: (next) => {
      if (same(size, next)) return
      size = next
      say(JSON.stringify({ resize: next }))
    },
    close: () => {
      closed = true
      socket.close()
    },
  }
}
