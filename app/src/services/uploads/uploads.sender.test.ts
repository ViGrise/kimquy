import { afterEach, beforeEach, expect, test, vi } from "vitest"
import { NodeAway } from "@/services/common/client"
import type { Client } from "@/services/common/client.type"
import { sendOrder } from "./uploads.sender"
import type { Arrivals, Chosen, Order } from "./uploads.type"

const MIB = 1024 * 1024

beforeEach(() => void vi.useFakeTimers())
afterEach(() => void vi.useRealTimers())

/** A node that keeps what arrives in memory, behind a proxy and a bad line. */
function badNode({
  most = Infinity,
  breaks = () => false,
  has = {} as Record<string, "same" | "other">,
}) {
  const kept = new Map<string, Uint8Array>()
  const published: Arrivals[] = []
  const pieces: number[] = []
  const answers = {
    checkArrivals: ({ files }: { files: { name: string }[] }) =>
      files.map(({ name }) => has[name] ?? "free"),
    openUpload: ({ key }: { key: string }) => {
      if (!kept.has(key)) kept.set(key, new Uint8Array())
      return { id: key, here: kept.get(key)?.length }
    },
    finishUploads: (arrivals: Arrivals) => {
      if (published.every((one) => one.attempt !== arrivals.attempt)) published.push(arrivals)
      return { job: String(published.length - 1) }
    },
    uploadJob: ({ job }: { job: string }) => ({
      files: published[Number(job)]?.files.map(() => ({ content: "", error: null })),
    }),
    dropUpload: ({ id }: { id: string }) => kept.delete(id),
  }
  const client = {
    call: async (method: keyof typeof answers, params: never) => {
      const answer = answers[method](params)
      if (breaks()) throw new NodeAway("the answer was lost")
      return answer
    },
    send: async ({ id, at, data }: { id: string; at: number; data: Blob }) => {
      if (data.size > most) return "tooLarge"
      const here = kept.get(id) ?? new Uint8Array()
      if (here.length !== at) return here.length
      const more = new Uint8Array(await data.arrayBuffer())
      const all = new Uint8Array(at + more.length)
      all.set(here)
      all.set(more, at)
      kept.set(id, all)
      pieces.push(more.length)
      if (breaks()) throw new NodeAway("the answer was lost")
      return all.length
    },
  } as unknown as Client
  return { client, kept, published, pieces }
}

const file = (path: string, size: number): Chosen => {
  const bytes = Uint8Array.from({ length: size }, (_, i) => (i * 31 + (i >> 8)) & 255)
  return { path, file: new File([bytes], path, { lastModified: 1 }) }
}

const order = (files: Chosen[]): Order => ({
  to: { catalog: { id: "ab", folder: "" } },
  label: "",
  files,
})

const listening = () => ({
  sent: vi.fn(),
  arrived: vi.fn(),
  away: vi.fn(),
  publishing: vi.fn(),
  done: vi.fn(),
  there: vi.fn(),
  kept: vi.fn(),
  failed: vi.fn(),
})

test("a file arrives whole though answers get lost and a proxy takes small pieces", async () => {
  let count = 0
  const node = badNode({ most: MIB, breaks: () => ++count % 3 === 0 })
  const listener = listening()
  const one = file("song.flac", 5 * MIB + 7)
  const sending = sendOrder(node.client, order([one]), listener, new AbortController().signal)
  await vi.runAllTimersAsync()
  await sending
  const [there] = node.kept.values()
  expect(there).toEqual(new Uint8Array(await one.file.arrayBuffer()))
  expect(Math.max(...node.pieces)).toBeLessThanOrEqual(MIB)
  expect(node.published).toHaveLength(1)
  expect(listener.done).toHaveBeenCalledWith([one])
  expect(listener.failed).not.toHaveBeenCalled()
})

test("the same file chosen again goes on where it stopped", async () => {
  const node = badNode({})
  const one = file("film.mkv", 20 * MIB)
  const stop = new AbortController()
  const { send } = node.client
  const cut = { ...node.client, call: node.client.call } as Client
  cut.send = async (piece) => {
    const there = await send(piece)
    // The page is closed after the first piece, so nothing tells the node.
    cut.call = () => new Promise(() => {})
    stop.abort(new Error("closed"))
    return there
  }
  await expect(sendOrder(cut, order([one]), listening(), stop.signal)).rejects.toThrow("closed")
  expect(node.pieces).toEqual([8 * MIB])

  const sending = sendOrder(node.client, order([one]), listening(), new AbortController().signal)
  await vi.runAllTimersAsync()
  await sending
  expect(node.pieces.reduce((sum, size) => sum + size)).toBe(20 * MIB)
  expect(node.published).toHaveLength(1)
})

test("many small files are published a batch at a time, and one the node refuses fails alone", async () => {
  const node = badNode({})
  const files = Array.from({ length: 250 }, (_, i) => file(`${i}.txt`, i))
  const { call } = node.client
  node.client.call = (async (method: "openUpload", params: { key: string; size: number }) => {
    if (method === "openUpload" && params.key.includes('"7.txt"')) throw new Error("no space")
    return call(method, params)
  }) as unknown as Client["call"]
  const listener = listening()
  const sending = sendOrder(node.client, order(files), listener, new AbortController().signal)
  await vi.runAllTimersAsync()
  await sending
  expect(node.published.map((one) => one.files.length)).toEqual([100, 100, 49])
  expect(listener.failed.mock.calls).toEqual([[files[7], "no space"]])
})

test("files the node has are not sent, unless they are to take the place of those", async () => {
  const has = { "old.txt": "same", "changed.txt": "other" } as const
  const files = ["old.txt", "changed.txt", "new.txt"].map((path) => file(path, 10))
  const [old, changed, fresh] = files
  const { signal } = new AbortController()
  const names = (node: ReturnType<typeof badNode>) =>
    node.published.flatMap((one) => one.files.map(({ name }) => name))

  const node = badNode({ has })
  const listener = listening()
  await sendOrder(node.client, order(files), listener, signal)
  expect(names(node)).toEqual(["new.txt"])
  expect(listener.there).toHaveBeenCalledExactlyOnceWith(old)
  expect(listener.kept).toHaveBeenCalledExactlyOnceWith(changed)
  expect(listener.done).toHaveBeenCalledWith([fresh])

  const replaced = badNode({ has })
  await sendOrder(replaced.client, { ...order(files), replace: true }, listening(), signal)
  expect(names(replaced).toSorted()).toEqual(["changed.txt", "new.txt", "old.txt"])
  expect(replaced.published[0]?.replace).toBe(true)
})
