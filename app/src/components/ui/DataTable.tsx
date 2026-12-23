import { twMerge } from "tailwind-merge"
import { type ReactNode, useCallback, useMemo, useState } from "react"
import { useTranslation } from "react-i18next"
import { type TableView, useTableStore } from "@/stores/useTableStore"
import { type SortValue, compare } from "@/utils/sort"
import { ColumnMenu } from "./ColumnMenu"
import { Icon } from "./Icon"
import { Table, td, th } from "./Table"

export interface Column<Row> {
  id: string
  name: string
  cell: (row: Row) => ReactNode
  /** What the column sorts by; a column without it cannot be sorted. */
  value?: (row: Row) => SortValue
  /** Aligned to the right, with digits of one width. */
  number?: boolean
  /** Left out until the person shows it. */
  hidden?: boolean
  className?: string
}

export interface DataTableProps<Row> {
  /** Names the table where the person's choice of columns and order is kept. */
  id: string
  /** The first column names the row, and always shows. */
  columns: Column<Row>[]
  rows: Row[]
  rowKey: (row: Row) => string
  /** The order until the person picks one; the order of `rows` when left out. */
  sort?: { column: string; down: boolean }
  minWidth: number
  /** Says what the rows are, where no heading does. */
  label?: string
}

const NO_VIEW: TableView = {}

/** A table whose columns sort and can be chosen, from its header. */
export function DataTable<Row>({
  id,
  columns,
  rows,
  rowKey,
  sort: firstSort,
  minWidth,
  label,
}: DataTableProps<Row>) {
  const { t } = useTranslation()
  const view = useTableStore((state) => state.views[id]) ?? NO_VIEW
  const change = useTableStore((state) => state.change)
  const [menu, setMenu] = useState<{ x: number; y: number }>()
  const closeMenu = useCallback(() => setMenu(undefined), [])
  const shown = columns.filter((c, i) => i === 0 || (view.shown?.[c.id] ?? !c.hidden))
  const sort = view.sort ?? firstSort
  const by = shown.find((c) => c.id === sort?.column)?.value
  const down = sort?.down ?? false
  const ordered = useMemo(
    () => (by ? [...rows].sort((a, b) => compare(by(a), by(b), down)) : rows),
    [rows, by, down],
  )

  return (
    <>
      <Table minWidth={minWidth} label={label}>
        <thead
          onContextMenu={(event) => {
            event.preventDefault()
            setMenu({ x: event.clientX, y: event.clientY })
          }}
        >
          <tr>
            {shown.map((column) => {
              const active = by !== undefined && sort?.column === column.id
              return (
                <th
                  key={column.id}
                  scope='col'
                  aria-sort={active ? (down ? "descending" : "ascending") : undefined}
                  className={twMerge(th, column.number && "text-right", column.className)}
                >
                  {column.value ? (
                    <button
                      type='button'
                      onClick={() =>
                        change(id, { sort: { column: column.id, down: active && !down } })
                      }
                      className={twMerge(
                        "inline-flex min-h-6 items-center gap-0.5 hover:text-ink",
                        column.number && "flex-row-reverse",
                        active && "text-ink",
                      )}
                    >
                      {column.name}
                      <span className='inline-grid w-3 place-items-center'>
                        {active && <Icon name={down ? "down" : "up"} size={11} />}
                      </span>
                    </button>
                  ) : (
                    column.name
                  )}
                </th>
              )
            })}
            <th className={twMerge(th, "sticky right-0 w-8 bg-white text-right")}>
              <button
                type='button'
                aria-label={t("common.table.columns")}
                title={t("common.table.columns")}
                aria-haspopup='dialog'
                onClick={(event) => {
                  const box = event.currentTarget.getBoundingClientRect()
                  setMenu({ x: box.right, y: box.bottom })
                }}
                className='inline-grid size-6 place-items-center hover:bg-mint-100 hover:text-ink'
              >
                <Icon name='columns' size={14} />
              </button>
            </th>
          </tr>
        </thead>
        <tbody>
          {ordered.map((row) => (
            <tr key={rowKey(row)}>
              <Cells columns={shown} row={row} />
            </tr>
          ))}
        </tbody>
      </Table>
      {menu && (
        <ColumnMenu
          table={id}
          at={menu}
          columns={columns.map((c, i) => ({
            id: c.id,
            name: c.name,
            shown: shown.includes(c),
            fixed: i === 0,
          }))}
          close={closeMenu}
        />
      )}
    </>
  )
}

function Cells<Row>({ columns, row }: { columns: Column<Row>[]; row: Row }) {
  return (
    <>
      {columns.map((column, i) =>
        i === 0 ? (
          <th
            key={column.id}
            scope='row'
            className={twMerge(td, "text-left font-semibold wrap-anywhere", column.className)}
          >
            {column.cell(row)}
          </th>
        ) : (
          <td
            key={column.id}
            className={twMerge(
              td,
              column.number && "text-right whitespace-nowrap tabular-nums",
              column.className,
            )}
          >
            {column.cell(row)}
          </td>
        ),
      )}
      <td className={td} />
    </>
  )
}
