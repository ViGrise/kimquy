import { create } from "zustand"
import type { Client } from "@/services/common/client.type"
import { sendOrder } from "@/services/uploads/uploads.sender"
import type { Chosen, Order, Upload } from "@/services/uploads/uploads.type"

interface UploadState {
  /** What is on its way or ended and is still shown. */
  uploads: Upload[]
  /** Sends the files of `order`, and calls `changed` when some are in place. */
  start: (client: Client, order: Order, changed: () => void) => void
  /** Sends the files again that failed. */
  retry: (id: number) => void
  /** Stops an order that is on its way, or hides one that ended. */
  close: (id: number) => void
}

/** What an order needs to go on, which no page shows. */
interface Run {
  client: Client
  order: Order
  changed: () => void
  stop: AbortController
  failed: Chosen[]
}

const runs = new Map<number, Run>()
let last = 0

/** Asks before the page is left while files are on their way. */
const guard = (event: BeforeUnloadEvent) => event.preventDefault()

export const useUploadStore = create<UploadState>()((set, get) => {
  const change = (id: number, next: (upload: Upload) => Partial<Upload>) =>
    set(({ uploads }) => {
      const all = uploads.map((one) => (one.id === id ? { ...one, ...next(one) } : one))
      window.removeEventListener("beforeunload", guard)
      if (all.some((one) => !one.ended)) window.addEventListener("beforeunload", guard)
      return { uploads: all }
    })

  const run = async (id: number, files: Chosen[]) => {
    const going = runs.get(id)
    if (!going) return
    const { client, order, stop, changed } = going
    const leave = ({ active }: Upload, { path }: Chosen) => {
      const { [path]: _, ...others } = active
      return others
    }
    const only = order.files.length === 1 ? order.title : undefined
    try {
      await sendOrder(
        client,
        { ...order, files, title: only },
        {
          sent: (file, bytes) =>
            change(id, (upload) => ({ active: { ...upload.active, [file.path]: bytes } })),
          arrived: (file) =>
            change(id, (upload) => ({
              active: leave(upload, file),
              sent: upload.sent + file.file.size,
            })),
          away: (away) => {
            if (get().uploads.find((one) => one.id === id)?.away !== away)
              change(id, () => ({ away }))
          },
          publishing: (publishing) => change(id, () => ({ publishing })),
          done: (files) => {
            change(id, (upload) => ({ done: upload.done + files.length }))
            changed()
          },
          failed: (file, error) => {
            going.failed.push(file)
            change(id, (upload) => ({
              active: leave(upload, file),
              failed: [...upload.failed, { path: file.path, error }],
            }))
          },
        },
        stop.signal,
      )
    } catch {
      // The person stopped it, and it is no longer shown.
    }
    change(id, () => ({ ended: true, active: {}, away: false }))
  }

  return {
    uploads: [],
    start: (client, order, changed) => {
      const id = ++last
      runs.set(id, { client, order, changed, stop: new AbortController(), failed: [] })
      const upload: Upload = {
        id,
        label: order.label,
        toFolder: "publishFolder" in order.to,
        files: order.files.length,
        bytes: order.files.reduce((sum, { file }) => sum + file.size, 0),
        done: 0,
        sent: 0,
        active: {},
        away: false,
        publishing: false,
        failed: [],
        ended: false,
      }
      set(({ uploads }) => ({ uploads: [...uploads, upload] }))
      void run(id, order.files)
    },
    retry: (id) => {
      const going = runs.get(id)
      if (!going) return
      const files = going.failed
      going.failed = []
      change(id, (upload) => {
        const sent = upload.bytes - files.reduce((sum, { file }) => sum + file.size, 0)
        return { failed: [], ended: false, sent: Math.max(0, sent) }
      })
      void run(id, files)
    },
    close: (id) => {
      runs.get(id)?.stop.abort(new Error("stopped"))
      runs.delete(id)
      set(({ uploads }) => ({ uploads: uploads.filter((one) => one.id !== id) }))
      change(id, () => ({}))
    },
  }
})
