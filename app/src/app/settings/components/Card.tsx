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
    // Cards side by side share the rows of their grid, so their titles are as high.
    <section className='min-w-0 border border-line lg:row-span-2 lg:grid lg:grid-rows-subgrid lg:gap-y-0'>
      <div className='flex min-h-11 flex-col justify-center border-b border-line bg-paper px-3 py-2'>
        <h2 className='font-display text-lg leading-snug font-bold'>{title}</h2>
        {note && <p className='text-sm text-muted'>{note}</p>}
      </div>
      <div className='flex flex-col gap-3 p-3'>{children}</div>
    </section>
  )
}
