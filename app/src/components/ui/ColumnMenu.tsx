import { useEffect, useRef } from "react"
import { createPortal } from "react-dom"
import { useTranslation } from "react-i18next"
import { useTableStore } from "@/stores/useTableStore"
import { isRtl } from "@/utils/direction"
import { Button } from "./Button"

const WIDTH = 210
const MARGIN = 8

interface Choice {
  id: string
  name: string
  shown: boolean
  fixed: boolean
}

/** The columns of a table to show, beside the point `at` of the window. */
export function ColumnMenu({
  table,
  at,
  columns,
  close,
}: {
  table: string
  at: { x: number; y: number }
  columns: Choice[]
  close: () => void
}) {
  const { t } = useTranslation()
  const change = useTableStore((state) => state.change)
  const reset = useTableStore((state) => state.reset)
  const menu = useRef<HTMLDivElement>(null)

  useEffect(() => {
    const opener = document.activeElement as HTMLElement | null
    menu.current?.querySelector<HTMLElement>("input:enabled")?.focus()
    const press = (event: PointerEvent) => {
      if (!menu.current?.contains(event.target as Node)) close()
    }
    const key = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return
      close()
      opener?.focus()
    }
    document.addEventListener("pointerdown", press)
    document.addEventListener("keydown", key)
    return () => {
      document.removeEventListener("pointerdown", press)
      document.removeEventListener("keydown", key)
    }
  }, [close])

  // The menu grows down from `at`, and stays inside the window.
  const left = Math.max(
    MARGIN,
    Math.min(isRtl() ? at.x : at.x - WIDTH, window.innerWidth - WIDTH - MARGIN),
  )
  const height = Math.min(window.innerHeight - 2 * MARGIN, 72 + columns.length * 32)
  const top = Math.max(MARGIN, Math.min(at.y + 4, window.innerHeight - height - MARGIN))
  return createPortal(
    <div
      ref={menu}
      role='dialog'
      aria-label={t("common.table.columns")}
      style={{ left, top, width: WIDTH }}
      className='fixed z-20 max-h-[calc(100dvh-16px)] overflow-y-auto border border-line-strong bg-surface shadow-lg'
    >
      {columns.map((column) => (
        <label
          key={column.id}
          className='flex min-h-control cursor-pointer items-center gap-2.5 px-3 text-sm hover:bg-tint has-disabled:cursor-default has-disabled:text-muted'
        >
          <input
            type='checkbox'
            checked={column.shown}
            disabled={column.fixed}
            className='accent-accent'
            onChange={(event) =>
              change(table, {
                shown: {
                  ...useTableStore.getState().views[table]?.shown,
                  [column.id]: event.target.checked,
                },
              })
            }
          />
          {column.name}
        </label>
      ))}
      <div className='border-t border-line p-2'>
        <Button
          onClick={() => {
            reset(table)
            close()
          }}
        >
          {t("common.table.reset")}
        </Button>
      </div>
    </div>,
    document.body,
  )
}
