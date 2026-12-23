import { twMerge } from "tailwind-merge"
import type { ReactNode } from "react"
import { Link } from "react-router"
import { Icon, type IconName } from "./Icon"
import { IconLabel } from "./IconLabel"

export function Page({
  title,
  icon,
  note,
  actions,
  back,
  fill,
  children,
}: {
  title: string
  /** Tells what kind of thing the title names. */
  icon?: IconName
  note?: ReactNode
  actions?: ReactNode
  back?: { to: string; text: string }
  /** Keeps the page as high as the window, so its parts scroll and not the page. */
  fill?: boolean
  children: ReactNode
}) {
  return (
    // Positioned, so what it holds scrolls with it and never makes the window scroll too.
    <main
      className={twMerge(
        "relative flex min-h-0 min-w-0 flex-1 flex-col gap-2.5 overflow-y-auto px-page pt-4 pb-5 max-md:gap-2 max-md:pt-2.5 max-md:pb-3",
        fill && "overflow-hidden pb-0 max-md:pb-0",
      )}
    >
      <header data-tauri-drag-region className='flex flex-wrap items-end justify-between gap-3'>
        <div data-tauri-drag-region className='min-w-0'>
          {back && (
            <Link
              to={back.to}
              className='inline-flex min-h-6 items-center gap-1 text-sm font-semibold text-accent'
            >
              <Icon name='back' size={14} />
              {back.text}
            </Link>
          )}
          <h1
            data-tauri-drag-region
            className='font-display text-2xl leading-tight font-bold tracking-[-0.4px] wrap-anywhere'
          >
            {icon ? (
              <IconLabel icon={icon} size={20}>
                {title}
              </IconLabel>
            ) : (
              title
            )}
          </h1>
          {note && (
            <p data-tauri-drag-region className='text-sm text-muted'>
              {note}
            </p>
          )}
        </div>
        <div className='flex flex-wrap gap-1.5'>{actions}</div>
      </header>
      {children}
    </main>
  )
}

export function Empty({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <div className='flex flex-col items-start gap-2 py-1'>
      <strong className='font-display text-lg font-bold'>{title}</strong>
      {children}
    </div>
  )
}
