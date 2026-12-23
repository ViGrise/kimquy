import { expect, test } from "vitest"
import { openShell } from "./terminal.service"
import type { ShellEnd } from "./terminal.type"

const TOKEN = "ab".repeat(32)
const SIZE = { columns: 80, rows: 24 }

/** A socket whose other end is the test, with what the page made of it. */
function connected() {
  const sent: (string | Uint8Array)[] = []
  const socket = {
    binaryType: "",
    closed: false,
    send: (data: string | Uint8Array) => void sent.push(data),
    close: () => void (socket.closed = true),
  } as unknown as WebSocket & { closed: boolean }
  const seen = { shell: "", output: [] as number[], ends: [] as ShellEnd[] }
  const shell = openShell(socket, TOKEN, SIZE, {
    started: (name) => (seen.shell = name),
    output: (bytes, shown) => {
      seen.output.push(...bytes)
      shown()
    },
    over: (end) => seen.ends.push(end),
  })
  const say = (data: unknown) =>
    socket.onmessage?.({
      data: data instanceof ArrayBuffer ? data : JSON.stringify(data),
    } as MessageEvent)
  const open = () => socket.onopen?.({} as Event)
  const lose = () => socket.onclose?.({} as CloseEvent)
  return { sent, socket, seen, shell, say, open, lose }
}

test("the token goes first, and nothing typed goes out before the shell runs", () => {
  const { sent, shell, open, say, seen } = connected()
  shell.input("rm")
  expect(sent).toEqual([])
  open()
  expect(sent.map((one) => JSON.parse(one as string))).toEqual([{ token: TOKEN, ...SIZE }])
  shell.input("early")
  expect(sent).toHaveLength(1)
  say({ started: { shell: "/bin/zsh" } })
  expect(seen.shell).toBe("/bin/zsh")
  shell.input("ls é\r")
  expect(sent[1]).toEqual(new TextEncoder().encode("ls é\r"))
})

test("bytes pass as they are both ways", () => {
  const { sent, socket, shell, open, say, seen } = connected()
  open()
  say({ started: { shell: "/bin/sh" } })
  expect(socket.binaryType).toBe("arraybuffer")
  // Half of a letter in UTF-8, and a mouse report above 127.
  say(new Uint8Array([0xc3, 0x1b, 0x00]).buffer)
  expect(seen.output).toEqual([0xc3, 0x1b, 0x00])
  expect(sent.at(-1)).toBe(JSON.stringify({ shown: 3 }))
  shell.bytes("\x1b[M\xff")
  expect(sent.at(-1)).toEqual(new Uint8Array([0x1b, 0x5b, 0x4d, 0xff]))
})

test("a new size is told once, also when it came while the shell began", () => {
  const { sent, shell, open, say } = connected()
  open()
  shell.resize({ columns: 100, rows: 30 })
  expect(sent).toHaveLength(1)
  say({ started: { shell: "/bin/sh" } })
  shell.resize({ columns: 100, rows: 30 })
  shell.resize({ columns: 60, rows: 30 })
  expect(sent.slice(1).map((one) => JSON.parse(one as string))).toEqual([
    { resize: { columns: 100, rows: 30 } },
    { resize: { columns: 60, rows: 30 } },
  ])
})

test("the page learns once why a shell is over", () => {
  const refused = connected()
  refused.open()
  refused.say({ error: "wrong access token", reason: "token" })
  refused.lose()
  expect(refused.seen.ends).toEqual([
    { how: "refused", reason: "token", error: "wrong access token" },
  ])

  const ended = connected()
  ended.open()
  ended.say({ started: { shell: "/bin/sh" } })
  ended.say({ ended: { code: 3 } })
  ended.lose()
  expect(ended.seen.ends).toEqual([{ how: "ended", code: 3 }])
  ended.shell.input("late")
  expect(ended.sent).toHaveLength(1)

  const broken = connected()
  broken.lose()
  expect(broken.seen.ends).toEqual([{ how: "broken", started: false }])

  const closed = connected()
  closed.open()
  closed.shell.close()
  closed.lose()
  expect(closed.socket.closed).toBe(true)
  expect(closed.seen.ends).toEqual([])
})
