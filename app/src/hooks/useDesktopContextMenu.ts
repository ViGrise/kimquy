import { useEffect } from "react"
import { inDesktopApp } from "@/services/nodes/nodes.service"

/**
 * The desktop app shows no browser menu on a right click, except where text
 * is edited, which keeps cut, copy and paste.
 */
export function useDesktopContextMenu() {
  useEffect(() => {
    if (!inDesktopApp()) return
    const block = (event: MouseEvent) => {
      const target = event.target as HTMLElement | null
      if (!target?.closest('input, textarea, [contenteditable="true"]')) event.preventDefault()
    }
    document.addEventListener("contextmenu", block)
    return () => document.removeEventListener("contextmenu", block)
  }, [])
}
