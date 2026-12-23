import { twMerge } from "tailwind-merge"
import type { ReactNode } from "react"

export function Panel({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <section className={twMerge("min-w-0 border border-line bg-surface p-panel", className)}>
      {children}
    </section>
  )
}

export function PanelTitle({ children, note }: { children: ReactNode; note?: ReactNode }) {
  return (
    <div className='mb-2.5'>
      <h2 className='font-display text-lg leading-snug font-bold'>{children}</h2>
      {note && <p className='text-sm text-muted'>{note}</p>}
    </div>
  )
}
