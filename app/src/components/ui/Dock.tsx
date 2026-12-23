import { type KeyboardEvent, type PointerEvent, type ReactNode, useRef } from "react"
import { useTranslation } from "react-i18next"

const LEAST = 120
/** What stays free above the dock. */
const ABOVE = 260
const STEP = 24

/** A panel fixed to the bottom of a page, whose upper edge the person drags. */
export function Dock({
  label,
  height,
  resize,
  folded,
  children,
}: {
  label: string
  /** In pixels; a share of the window when left out. */
  height: number | undefined
  /** Called with the height the person set, or nothing for the default. */
  resize: (height: number | undefined) => void
  /** Shows only the first line of the content. */
  folded: boolean
  children: ReactNode
}) {
  const { t } = useTranslation()
  const dock = useRef<HTMLElement>(null)
  const drag = useRef<{ y: number; height: number }>(undefined)
  const most = () => Math.max(LEAST, (dock.current?.parentElement?.clientHeight ?? 0) - ABOVE)
  const set = (wanted: number) => resize(Math.round(Math.max(LEAST, Math.min(wanted, most()))))
  const now = () => dock.current?.offsetHeight ?? LEAST
  const move = (event: PointerEvent) => {
    if (drag.current) set(drag.current.height + drag.current.y - event.clientY)
  }
  return (
    <section
      ref={dock}
      aria-label={label}
      className='relative -mx-page flex shrink-0 flex-col border-t border-line bg-surface'
      style={
        folded
          ? undefined
          : { height: height ?? "min(280px, 42%)", maxHeight: `max(${LEAST}px, 100% - ${ABOVE}px)` }
      }
    >
      {!folded && (
        <div
          role='separator'
          aria-orientation='horizontal'
          aria-label={t("common.dock.resize")}
          aria-valuenow={height}
          title={t("common.dock.hint")}
          tabIndex={0}
          onPointerDown={(event) => {
            event.currentTarget.setPointerCapture(event.pointerId)
            drag.current = { y: event.clientY, height: now() }
          }}
          onPointerMove={move}
          onLostPointerCapture={() => {
            drag.current = undefined
          }}
          onDoubleClick={() => resize(undefined)}
          onKeyDown={(event: KeyboardEvent) => {
            const step = event.key === "ArrowUp" ? STEP : event.key === "ArrowDown" ? -STEP : 0
            if (!step) return
            event.preventDefault()
            set(now() + step)
          }}
          className='group absolute inset-x-0 -top-1.5 z-10 grid h-3 cursor-row-resize touch-none place-items-center'
        >
          <span className='h-1 w-11 bg-line-strong group-hover:bg-forest-500 group-focus-visible:bg-forest-500' />
        </div>
      )}
      {children}
    </section>
  )
}
