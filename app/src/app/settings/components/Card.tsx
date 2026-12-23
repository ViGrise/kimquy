import type { ReactNode } from "react"

/** A part of a settings tab under a title, framed as the sections of options are. */
export function Card({
  title,
  note,
  children,
}: {
  title: string
  note?: string
  children: ReactNode
}) {
  return (
    <section className='min-w-0 border border-line'>
      <h2 className='flex min-h-11 items-center border-b border-line bg-paper px-3 font-display text-lg font-bold'>
        {title}
      </h2>
      <div className='flex flex-col gap-3 p-3'>
        {note && <p className='text-sm text-muted'>{note}</p>}
        {children}
      </div>
    </section>
  )
}
