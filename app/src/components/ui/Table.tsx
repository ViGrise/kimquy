import type { ReactNode } from "react"

export const th =
  "border-b border-[#cfdcd2] px-2 py-1.5 text-left text-xs font-semibold text-muted whitespace-nowrap"
export const td = "border-b border-line-soft px-2 py-1 align-middle h-[34px]"

export function Table({
  children,
  minWidth,
  label,
}: {
  children: ReactNode
  minWidth: number
  label?: string
}) {
  return (
    <div className='overflow-x-auto'>
      <table
        aria-label={label}
        className='w-full border-separate border-spacing-0 [&_tbody_tr:last-child>*]:border-b-0 [&_tr>*:first-child]:pl-0 [&_tr>*:last-child]:pr-0'
        style={{ minWidth }}
      >
        {children}
      </table>
    </div>
  )
}
