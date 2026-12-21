import { twMerge } from "tailwind-merge"
import { useTranslation } from "react-i18next"
import type { Status } from "@/services/node/node.type"
import type { Tone } from "@/utils/health"

const FILLS: Record<Tone, string> = {
  good: "bg-forest-500",
  warn: "bg-warn",
  bad: "bg-bad",
  quiet: "bg-muted",
}

/** Live pieces of the weakest file, with a line at the number to keep. */
export function PieceBar({ status, tone }: { status: Status; tone: Tone }) {
  const { t } = useTranslation()
  const all = status.piecesPerGroup
  const weakest = status.weakest
  if (!weakest || all === 0) return null
  const label = t("common.pieces.bar", { live: weakest.live, all, target: weakest.target })
  return (
    <div role='img' aria-label={label} className='relative flex h-2.5 gap-px'>
      {Array.from({ length: all }, (_, i) => (
        <span
          // The pieces are told apart by their place alone.
          key={i}
          className={twMerge("flex-1", i < weakest.live ? FILLS[tone] : "bg-empty")}
        />
      ))}
      {weakest.target < all && (
        <span
          className='absolute -inset-y-1 -ml-px w-0.5 bg-ink'
          style={{ left: `${(weakest.target / all) * 100}%` }}
        />
      )}
    </div>
  )
}

/** Each piece of the weakest file as a square, on a dark ground. */
export function PieceGrid({ live, all }: { live: number; all: number }) {
  const { t } = useTranslation()
  return (
    <div
      role='img'
      aria-label={t("common.pieces.grid", { live, all })}
      className='grid grid-cols-20 gap-1 max-lg:grid-cols-10'
    >
      {Array.from({ length: all }, (_, i) => (
        <span
          key={i}
          className={twMerge(
            "h-6",
            i < live ? "bg-mint-200" : "border border-dashed border-[#6f9a7e]",
          )}
        />
      ))}
    </div>
  )
}
