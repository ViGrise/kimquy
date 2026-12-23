import { twMerge } from "tailwind-merge"
import { Fragment, type KeyboardEvent, type ReactNode, useCallback, useMemo, useState } from "react"
import { useTranslation } from "react-i18next"
import { type TableView, useTableStore } from "@/stores/useTableStore"
import { isRtl } from "@/utils/direction"
import { type SortValue, compare } from "@/utils/sort"
import { ColumnMenu } from "./ColumnMenu"
import { Icon, type IconName } from "./Icon"
import { Pill } from "./Pill"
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

/** Puts rows under a line for each group, which folds them. */
export interface Grouping<Row> {
  /** The group of a row. */
  of: (row: Row) => string
  name: (group: string) => string
  /** Shown before the name of a group. */
  icon?: (group: string) => IconName | undefined
  /** What a column says of the whole group. */
  cell?: (column: string, rows: Row[]) => ReactNode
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
  /** Takes the height its parent leaves and scrolls under its header. */
  fill?: boolean
  group?: Grouping<Row>
  /** Whether a row stays above the others in every order. */
  lead?: (row: Row) => boolean
  /** The key of the row that is selected. */
  selected?: string
  select?: (row: Row) => void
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
  fill,
  group,
  lead,
  selected,
  select,
}: DataTableProps<Row>) {
  const { t } = useTranslation()
  const view = useTableStore((state) => state.views[id]) ?? NO_VIEW
  const change = useTableStore((state) => state.change)
  const [folded, setFolded] = useState<ReadonlySet<string>>(new Set())
  const [menu, setMenu] = useState<{ x: number; y: number }>()
  const closeMenu = useCallback(() => setMenu(undefined), [])
  const shown = columns.filter((c, i) => i === 0 || (view.shown?.[c.id] ?? !c.hidden))
  const sort = view.sort === undefined ? firstSort : view.sort
  const by = shown.find((c) => c.id === sort?.column)?.value
  const down = sort?.down ?? false
  const ordered = useMemo(() => {
    const inOrder = by ? [...rows].sort((a, b) => compare(by(a), by(b), down)) : rows
    if (!lead) return inOrder
    return [...inOrder.filter(lead), ...inOrder.filter((row) => !lead(row))]
  }, [rows, by, down, lead])

  const line = (row: Row) => {
    const key = rowKey(row)
    return (
      <tr
        key={key}
        {...(select && {
          tabIndex: 0,
          "aria-selected": key === selected,
          onClick: () => select(row),
          onKeyDown: (event: KeyboardEvent) => {
            if (event.key !== "Enter" && event.key !== " ") return
            event.preventDefault()
            select(row)
          },
        })}
        className={twMerge(
          select && "cursor-pointer hover:bg-paper",
          key === selected && "bg-tint hover:bg-tint",
          group && "[&>*:first-child]:!ps-10",
        )}
      >
        <Cells columns={shown} row={row} />
      </tr>
    )
  }

  return (
    <>
      <Table minWidth={minWidth} label={label} fill={fill}>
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
                  className={twMerge(th, column.number && "text-end", column.className)}
                >
                  {column.value ? (
                    <button
                      type='button'
                      // Up, then down, then the order the rows came in.
                      onClick={() =>
                        change(id, {
                          sort: active && down ? null : { column: column.id, down: active },
                        })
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
            <th className={twMerge(th, "sticky end-0 w-8 bg-surface text-end")}>
              <button
                type='button'
                aria-label={t("common.table.columns")}
                title={t("common.table.columns")}
                aria-haspopup='dialog'
                onClick={(event) => {
                  const box = event.currentTarget.getBoundingClientRect()
                  setMenu({ x: isRtl() ? box.left : box.right, y: box.bottom })
                }}
                className='inline-grid size-6 place-items-center hover:bg-tint hover:text-ink'
              >
                <Icon name='columns' size={14} />
              </button>
            </th>
          </tr>
        </thead>
        <tbody>
          {group
            ? groupsOf(ordered, group).map(([key, members]) => (
                <Fragment key={key}>
                  <GroupLine
                    columns={shown}
                    group={group}
                    name={group.name(key)}
                    icon={group.icon?.(key)}
                    members={members}
                    folded={folded.has(key)}
                    fold={() =>
                      setFolded((before) => {
                        const next = new Set(before)
                        if (!next.delete(key)) next.add(key)
                        return next
                      })
                    }
                  />
                  {!folded.has(key) && members.map(line)}
                </Fragment>
              ))
            : ordered.map(line)}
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

/** The groups by name, each with its rows in their order. */
function groupsOf<Row>(rows: Row[], { of, name }: Grouping<Row>): [string, Row[]][] {
  const groups = new Map<string, Row[]>()
  for (const row of rows) {
    const members = groups.get(of(row))
    if (members) members.push(row)
    else groups.set(of(row), [row])
  }
  return [...groups].sort(([a], [b]) => compare(name(a), name(b), false))
}

function GroupLine<Row>({
  columns,
  group,
  name,
  icon,
  members,
  folded,
  fold,
}: {
  columns: Column<Row>[]
  group: Grouping<Row>
  name: string
  icon?: IconName
  members: Row[]
  folded: boolean
  fold: () => void
}) {
  return (
    <tr onClick={fold} className='cursor-pointer bg-paper font-semibold hover:bg-line-soft'>
      {columns.map((column, i) =>
        i === 0 ? (
          <th key={column.id} scope='rowgroup' className={twMerge(td, "text-start")}>
            <button
              type='button'
              aria-expanded={!folded}
              onClick={(event) => {
                event.stopPropagation()
                fold()
              }}
              className='inline-flex min-h-6 items-center gap-2 text-start'
            >
              <span className={folded ? "-rotate-90 rtl:rotate-90" : undefined}>
                <Icon name='chevron' size={14} />
              </span>
              {icon && (
                <span className='shrink-0 text-muted'>
                  <Icon name={icon} />
                </span>
              )}
              {name}
              <Pill tone='neutral'>{members.length}</Pill>
            </button>
          </th>
        ) : (
          <td
            key={column.id}
            className={twMerge(
              td,
              column.number && "text-end whitespace-nowrap tabular-nums",
              column.className,
            )}
          >
            {group.cell?.(column.id, members)}
          </td>
        ),
      )}
      <td className={td} />
    </tr>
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
            className={twMerge(td, "text-start font-semibold wrap-anywhere", column.className)}
          >
            {column.cell(row)}
          </th>
        ) : (
          <td
            key={column.id}
            className={twMerge(
              td,
              column.number && "text-end whitespace-nowrap tabular-nums",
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
