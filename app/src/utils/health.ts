import type { Status } from "@/services/node/node.type"

export type Tone = "good" | "warn" | "bad" | "quiet"

export interface Health {
  tone: Tone
  /** What the status means, as a key under `common.health`. */
  state: "empty" | "unknown" | "atRisk" | "needsHolders" | "rebuilding" | "healthy"
  /** More holders that would put every piece on a machine of its own. */
  missing: number
}

/** What a catalog's status means, in a few words. */
export function health(status: Status): Health {
  const giving = status.holders.filter((h) => h.space > 0 && h.standing !== "lost").length
  const missing = Math.max(0, status.piecesPerGroup - giving)
  const { weakest } = status
  if (status.files === 0) return { tone: "quiet", state: "empty", missing: 0 }
  if (!weakest) return { tone: "quiet", state: "unknown", missing }
  if (weakest.live < weakest.needed) return { tone: "bad", state: "atRisk", missing }
  if (missing > 0) {
    const few = weakest.live < status.piecesPerGroup * 0.75
    return { tone: few ? "bad" : "warn", state: "needsHolders", missing }
  }
  if (status.belowTarget > 0) return { tone: "warn", state: "rebuilding", missing }
  return { tone: "good", state: "healthy", missing }
}
