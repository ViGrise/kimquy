import { NodeAway } from "@/services/common/client"
import type { Client } from "@/services/common/client.type"
import {
  BATCH_BYTES,
  BATCH_FILES,
  CHECKED_AT_ONCE,
  JOB_AGAIN,
  LONGEST_PAUSE,
  PAUSE,
  PIECE,
  SIDE_BY_SIDE,
  SMALLEST_PIECE,
} from "./uploads.constant"
import type { Arrivals, Chosen, Order } from "./uploads.type"

/** Told of what happens to the files of an order. */
export interface Listener {
  /** How many bytes of a file are on the node. */
  sent: (file: Chosen, bytes: number) => void
  /** The whole file is there. */
  arrived: (file: Chosen) => void
  away: (away: boolean) => void
  publishing: (publishing: boolean) => void
  /** The files are where they belong. */
  done: (files: Chosen[]) => void
  /** The same file was there already, at `at` when that is another path. */
  there: (file: Chosen, at?: string) => void
  /** A different file is at the path, and stays. */
  kept: (file: Chosen) => void
  failed: (file: Chosen, error: string) => void
}

const wait = (ms: number, signal: AbortSignal) =>
  new Promise<void>((resolve, reject) => {
    const stop = () => {
      window.clearTimeout(timer)
      reject(signal.reason as Error)
    }
    const timer = window.setTimeout(() => {
      signal.removeEventListener("abort", stop)
      resolve()
    }, ms)
    signal.addEventListener("abort", stop, { once: true })
  })

/**
 * Sends the files of an order and has the node publish them, a batch at a
 * time. It goes on through broken connections and restarts of the node until
 * `signal` stops it. The same files chosen again go on where they stopped.
 */
export async function sendOrder(
  client: Client,
  order: Order,
  listener: Listener,
  signal: AbortSignal,
): Promise<void> {
  const queue: Chosen[] = []
  let whole: { id: string; from: Chosen }[] = []
  let publishing = Promise.resolve()
  /** Files that are on the node, whole or in part, and not handed over to be published. */
  const waiting = new Set<string>()
  // What a proxy refused once is not tried again.
  let largest = PIECE

  /** Waits after a step that the node did not answer; any other error ends the file. */
  const rest = async (error: unknown, pause: number) => {
    signal.throwIfAborted()
    if (!(error instanceof NodeAway)) throw error
    listener.away(true)
    await wait(pause, signal)
    return Math.min(LONGEST_PAUSE, pause * 2)
  }

  /** Makes a call until the node answers it. */
  const insist = async <T>(call: () => Promise<T>): Promise<T> => {
    for (let pause = PAUSE; ;) {
      try {
        const answer = await call()
        listener.away(false)
        return answer
      } catch (e) {
        pause = await rest(e, pause)
      }
    }
  }

  const sendFile = async (from: Chosen): Promise<string> => {
    const { file, path } = from
    const key = JSON.stringify([order.to, path, file.lastModified])
    let size = largest
    for (let pause = PAUSE; ;) {
      try {
        const opened = await client.call("openUpload", { key, size: file.size })
        waiting.add(opened.id)
        let here = opened.here
        while (here < file.size) {
          signal.throwIfAborted()
          listener.sent(from, here)
          const at = here
          const answer = await client.send({
            id: opened.id,
            at,
            data: file.slice(at, at + size),
            progress: (bytes) => listener.sent(from, Math.min(file.size, at + bytes)),
            signal,
          })
          if (answer === "tooLarge") {
            if (size <= SMALLEST_PIECE) throw new Error("a proxy on the way refuses the file")
            size = largest = Math.max(SMALLEST_PIECE, size / 2)
            continue
          }
          here = answer
          size = Math.min(largest, size * 2)
          pause = PAUSE
          listener.away(false)
        }
        return opened.id
      } catch (e) {
        // A file that was moved or changed breaks a request as a lost line does.
        if (e instanceof NodeAway) await file.slice(0, 1).arrayBuffer()
        size = Math.max(SMALLEST_PIECE, size / 2)
        pause = await rest(e, pause)
      }
    }
  }

  const publish = async (batch: typeof whole) => {
    listener.publishing(true)
    const arrivals: Arrivals = {
      to: order.to,
      claim: order.claim,
      files: batch.map(({ id, from }) => ({
        id,
        name: from.path,
        size: from.file.size,
        title: order.files.length === 1 ? order.title : undefined,
      })),
      replace: order.replace,
      attempt: `${Date.now()} ${Math.random()}`,
    }
    try {
      for (const { id } of batch) waiting.delete(id)
      const { job } = await insist(() => client.call("finishUploads", arrivals))
      for (;;) {
        const { files } = await insist(() => client.call("uploadJob", { job }))
        if (files) {
          const published: Chosen[] = []
          batch.forEach(({ from }, i) => {
            const { error, there } = files[i] ?? {}
            if (error) listener.failed(from, error)
            else if (there !== undefined) listener.there(from, there)
            else published.push(from)
          })
          listener.done(published)
          return
        }
        await wait(JOB_AGAIN, signal)
      }
    } catch (e) {
      signal.throwIfAborted()
      for (const { from } of batch) listener.failed(from, (e as Error).message)
    } finally {
      listener.publishing(false)
    }
  }
  const flush = () => {
    const batch = whole
    whole = []
    if (batch.length > 0) publishing = publishing.then(() => publish(batch))
  }

  /** Leaves out what the node has already. */
  const check = async () => {
    if (order.replace) return queue.push(...order.files)
    for (let i = 0; i < order.files.length; i += CHECKED_AT_ONCE) {
      const some = order.files.slice(i, i + CHECKED_AT_ONCE)
      const files = some.map(({ path, file }) => ({ name: path, size: file.size }))
      const there = await insist(() => client.call("checkArrivals", { to: order.to, files }))
      some.forEach((file, at) => {
        if (there[at] === "same") listener.there(file)
        else if (there[at] === "other") listener.kept(file)
        else queue.push(file)
      })
    }
  }

  const work = async () => {
    for (let from = queue.shift(); from; from = queue.shift()) {
      try {
        const id = await sendFile(from)
        // Another file may have begun a new batch meanwhile.
        whole.push({ id, from })
        listener.arrived(from)
      } catch (e) {
        signal.throwIfAborted()
        listener.failed(from, (e as Error).message)
      }
      const bytes = whole.reduce((sum, one) => sum + one.from.file.size, 0)
      if (whole.length >= BATCH_FILES || bytes >= BATCH_BYTES) flush()
    }
  }
  try {
    await check()
    await Promise.all(Array.from({ length: SIDE_BY_SIDE }, work))
    flush()
    await publishing
  } finally {
    // What the person stopped takes no space on the node.
    if (signal.aborted) {
      for (const id of waiting) void client.call("dropUpload", { id }).catch(() => {})
    }
  }
}
