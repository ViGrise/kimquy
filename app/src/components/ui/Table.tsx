import { twMerge } from "tailwind-merge"
import type { ReactNode } from "react"

export const th =
  "border-b border-line-strong px-2 py-1.5 text-start text-xs font-semibold text-muted whitespace-nowrap"
export const td = "border-b border-line-soft px-2 py-1 align-middle h-[34px]"

export function Table({
  children,
  minWidth,
  label,
  fill,
}: {
  children: ReactNode
  minWidth: number
  label?: string
  /** Takes the height its parent leaves and scrolls under its header. */
  fill?: boolean
}) {
  return (
    <div
      className={
        fill
          ? "relative min-h-0 flex-1 overflow-auto [&_thead_th]:sticky [&_thead_th]:top-0 [&_thead_th]:z-10 [&_thead_th]:bg-surface"
          : "relative overflow-x-auto"
      }
    >
      <table
        aria-label={label}
        className={twMerge(
          // Names may break anywhere, so without a least width the other columns press them flat.
          "[&_tr>*:first-child]:min-w-56",
          "w-full border-separate border-spacing-0 [&_tr>*:first-child]:ps-0 [&_tr>*:last-child]:pe-0",
          fill
            ? "[&_tr>*:first-child]:ps-3.5 [&_tr>*:last-child]:pe-3.5"
            : "[&_tbody_tr:last-child>*]:border-b-0",
        )}
        style={{ minWidth }}
      >
        {children}
      </table>
    </div>
  )
}
