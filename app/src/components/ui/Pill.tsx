import { twMerge } from "tailwind-merge"
import type { ReactNode } from "react"
import type { Tone } from "@/utils/health"

/** A health tone, or `neutral` for a plain fact about something. */
export type PillTone = Tone | "neutral"

const PILLS: Record<PillTone, string> = {
  good: "bg-mint-100 text-forest-600",
  warn: "bg-warn-soft text-warn-ink",
  bad: "bg-bad-soft text-bad-ink",
  quiet: "bg-empty text-muted",
  neutral: "bg-neutral-soft text-neutral-ink",
}

export function Pill({ tone, children }: { tone: PillTone; children: ReactNode }) {
  return (
    <span
      className={twMerge(
        "inline-flex items-center px-1.5 py-0.5 text-xs leading-tight font-semibold whitespace-nowrap",
        PILLS[tone],
      )}
    >
      {children}
    </span>
  )
}
