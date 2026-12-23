import { useEffect, useRef, useState } from "react"
import type { Chosen } from "@/services/uploads/uploads.type"
import { droppedFrom } from "@/utils/chosen"

/** How long after the last sign of files over the window they are gone, in milliseconds. */
const GONE = 700

interface Taker {
  take: (files: Chosen[]) => void
  /** Whether it takes files for the page, which a dialog on it covers. */
  page: boolean
}

/** Who asks for dropped files; the last one gets them, and one of a page only without another. */
const takers: Taker[] = []
const chosenTaker = () => takers.findLast(({ page }) => !page) ?? takers.at(-1)

const hasFiles = (event: DragEvent) => !!event.dataTransfer?.types.includes("Files")

/**
 * Has `take` called with files and folders that are dropped anywhere on the
 * window, unless it is left out. Tells whether files are over the window.
 */
export function useFileDrop(take: Taker["take"] | undefined, { page = false } = {}): boolean {
  const [over, setOver] = useState(false)
  const latest = useRef(take)
  useEffect(() => {
    latest.current = take
  })
  const takes = !!take
  useEffect(() => {
    if (!takes) return
    const own: Taker = { take: (files) => latest.current?.(files), page }
    takers.push(own)
    let timer: number | undefined
    const end = () => {
      window.clearTimeout(timer)
      setOver(false)
    }
    const isOwn = (event: DragEvent) =>
      hasFiles(event) && chosenTaker() === own && !(page && document.querySelector("dialog[open]"))
    const drag = (event: DragEvent) => {
      if (!isOwn(event)) return
      event.preventDefault()
      if (event.dataTransfer) event.dataTransfer.dropEffect = "copy"
      setOver(true)
      // Web views do not agree on what tells that the files left the window.
      window.clearTimeout(timer)
      timer = window.setTimeout(end, GONE)
    }
    const drop = async (event: DragEvent) => {
      if (!isOwn(event) || !event.dataTransfer) return
      event.preventDefault()
      end()
      const files = await droppedFrom(event.dataTransfer.items)
      if (files.length > 0) own.take(files)
    }
    window.addEventListener("dragover", drag)
    window.addEventListener("drop", drop)
    return () => {
      takers.splice(takers.indexOf(own), 1)
      window.removeEventListener("dragover", drag)
      window.removeEventListener("drop", drop)
      end()
    }
  }, [takes, page])
  return over
}

/** Keeps the page when files are dropped that nobody takes, which would open them instead. */
export function useStrayDrops() {
  useEffect(() => {
    const stay = (event: DragEvent) => {
      if (event.defaultPrevented || !hasFiles(event)) return
      event.preventDefault()
      if (event.dataTransfer) event.dataTransfer.dropEffect = "none"
    }
    window.addEventListener("dragover", stay)
    window.addEventListener("drop", stay)
    return () => {
      window.removeEventListener("dragover", stay)
      window.removeEventListener("drop", stay)
    }
  }, [])
}
