import { useEffect } from "react"

/** Keeps the page when a file is dropped beside the place for it, which would open the file instead. */
export function useStrayDrops() {
  useEffect(() => {
    const stay = (event: DragEvent) => {
      if (event.defaultPrevented || !event.dataTransfer?.types.includes("Files")) return
      event.preventDefault()
      event.dataTransfer.dropEffect = "none"
    }
    window.addEventListener("dragover", stay)
    window.addEventListener("drop", stay)
    return () => {
      window.removeEventListener("dragover", stay)
      window.removeEventListener("drop", stay)
    }
  }, [])
}
