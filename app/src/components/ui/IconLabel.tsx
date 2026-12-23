import type { ReactNode } from "react"
import { Icon, type IconName } from "./Icon"

/** A name after the icon that tells what kind of thing it names. */
export function IconLabel({
  icon,
  size,
  children,
}: {
  icon: IconName
  size?: number
  children: ReactNode
}) {
  return (
    <span className='flex items-center gap-2'>
      <span className='shrink-0 text-muted'>
        <Icon name={icon} size={size} />
      </span>
      {/* A name reads in its own direction, whatever that of the page. */}
      <span dir='auto' className='min-w-0'>
        {children}
      </span>
    </span>
  )
}
