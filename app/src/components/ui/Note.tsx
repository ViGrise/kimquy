import { twMerge } from "tailwind-merge"
import type { ReactNode } from "react"

const NOTES: Record<"warn" | "bad" | "good", string> = {
  warn: "border-warn bg-warn-soft text-warn-ink",
  bad: "border-bad bg-bad-soft text-bad-ink",
  good: "border-forest-500 bg-mint-100 text-forest-800",
}

export function Note({
  tone,
  title,
  children,
}: {
  tone: "warn" | "bad" | "good"
  title: ReactNode
  children?: ReactNode
}) {
  return (
    <div className={twMerge("flex flex-col gap-1.5 border-l-3 px-3 py-2.5", NOTES[tone])}>
      <strong className='font-bold'>{title}</strong>
      {children}
    </div>
  )
}
