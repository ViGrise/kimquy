import { twMerge } from "tailwind-merge"
import { NavLink } from "react-router"
import { number } from "@/utils/format"

export interface PageTab {
  to: string
  name: string
  count?: number
}

/** The parts of a page, each with an address of its own. */
export function PageTabs({ label, tabs }: { label: string; tabs: PageTab[] }) {
  return (
    <nav aria-label={label} className='flex shrink-0 overflow-x-auto border-b border-line-strong'>
      {tabs.map((tab) => (
        <NavLink
          key={tab.to}
          to={tab.to}
          end
          className={({ isActive }) =>
            twMerge(
              "inline-flex min-h-control shrink-0 items-center gap-1.5 border-b-2 border-transparent px-3 text-sm font-semibold text-muted hover:text-ink",
              isActive && "border-accent text-ink",
            )
          }
        >
          {tab.name}
          {tab.count !== undefined && (
            <span className='bg-empty px-1.5 text-xs text-muted tabular-nums'>
              {number(tab.count)}
            </span>
          )}
        </NavLink>
      ))}
    </nav>
  )
}
