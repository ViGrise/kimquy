import { post } from "@/services/common/client"
import { listenToServer } from "@/services/common/listen"
import { inDesktopApp } from "@/services/nodes/nodes.service"
import type { GuestClient } from "./guest.type"

/**
 * How often a page for guests looks again while the node tells it of changes,
 * and while it does not, in milliseconds. Many may be open at once.
 */
const GUEST_LOOK_AGAIN = { told: 5 * 60_000, untold: 60_000 }

/** The node behind this page when the page is the one for guests. */
export async function connectAsGuest(): Promise<GuestClient | null> {
  if (import.meta.env.SAMPLE_DATA) {
    if (!new URLSearchParams(window.location.search).has("guest")) return null
    return (await import("./guest.sample")).sampleGuestClient()
  }
  if (inDesktopApp()) return null
  const response = await fetch("/api/site").catch(() => null)
  const site = (await response?.json().catch(() => null)) as {
    guest?: boolean
    name?: string | null
    showsNode?: boolean
  } | null
  if (!site?.guest) return null
  return {
    name: site.name ?? null,
    showsNode: site.showsNode ?? false,
    call: (method, params) => post("/api/call", { method, params }) as Promise<never>,
    address: (file) => `/api/files/${file.catalog}/${file.content}`,
    watch: (changed) => listenToServer(changed, GUEST_LOOK_AGAIN),
  }
}
