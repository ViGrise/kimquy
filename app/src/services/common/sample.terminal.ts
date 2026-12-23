// A made-up shell that speaks the protocol of `/api/terminal`, for work on the
// page without a node. The token `0` 64 times is refused.
const PROMPT = "\x1b[32mlibrary@node\x1b[0m:\x1b[34m~\x1b[0m$ "
const ANSWERS: Record<string, string> = {
  help: "Made-up commands: help, ls, colors, size, exit",
  ls: "\x1b[34mkimquy\x1b[0m  \x1b[34mpublish\x1b[0m  recovery.key",
  colors: Array.from(
    { length: 16 },
    (_, i) => `\x1b[${i < 8 ? 30 + i : 82 + i}mcolor ${i}\x1b[0m${i % 8 === 7 ? "\r\n" : " "}`,
  ).join(""),
}

export function sampleSocket(): WebSocket {
  const encoder = new TextEncoder()
  let columns = 0
  let rows = 0
  let line = ""
  let begun = false
  const socket = {
    binaryType: "blob",
    onopen: null as (() => void) | null,
    onmessage: null as ((event: { data: unknown }) => void) | null,
    onclose: null as (() => void) | null,
    send: (data: string | Uint8Array) => {
      if (typeof data !== "string") return typed(new TextDecoder().decode(data))
      const said = JSON.parse(data)
      if (begun) {
        if (said.resize) ({ columns, rows } = said.resize)
        return
      }
      if (said.token === "0".repeat(64)) {
        say({ error: "wrong access token", reason: "token" })
        return socket.close()
      }
      begun = true
      ;({ columns, rows } = said)
      say({ started: { shell: "/bin/sample" } })
      print(`Nothing here runs. Type help.\r\n${PROMPT}`)
    },
    close: () => void setTimeout(() => socket.onclose?.()),
  }
  const say = (what: object) => socket.onmessage?.({ data: JSON.stringify(what) })
  const print = (text: string) => socket.onmessage?.({ data: encoder.encode(text).buffer })
  const run = (command: string) => {
    if (command === "exit") {
      say({ ended: { code: 0 } })
      return socket.close()
    }
    const answer = command === "size" ? `${columns} columns, ${rows} rows` : ANSWERS[command]
    print(`${command ? `${answer ?? `${command}: not found`}\r\n` : ""}${PROMPT}`)
  }
  const typed = (text: string) => {
    for (const key of text) {
      if (key === "\r") {
        print("\r\n")
        run(line.trim())
        line = ""
      } else if (key === "\x7f") {
        if (line) print("\b \b")
        line = line.slice(0, -1)
      } else if (key === "\x03") {
        line = ""
        print(`^C\r\n${PROMPT}`)
      } else if (key >= " ") {
        line += key
        print(key)
      }
    }
  }
  setTimeout(() => socket.onopen?.())
  return socket as unknown as WebSocket
}
