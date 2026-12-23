import { create } from "zustand"
import { persist } from "zustand/middleware"

export interface TableView {
  /** The order the person picked; null for none, unset for that of the table. */
  sort?: { column: string; down: boolean } | null
  /** Columns shown or hidden by the person; the others follow their default. */
  shown?: Record<string, boolean>
}

interface TableState {
  views: Record<string, TableView>
  change: (table: string, view: TableView) => void
  reset: (table: string) => void
}

/** How the person arranged each table, kept in this browser or app. */
export const useTableStore = create<TableState>()(
  persist(
    (set) => ({
      views: {},
      change: (table, view) =>
        set(({ views }) => ({ views: { ...views, [table]: { ...views[table], ...view } } })),
      reset: (table) =>
        set(({ views }) => ({
          views: Object.fromEntries(Object.entries(views).filter(([id]) => id !== table)),
        })),
    }),
    { name: "kimquy-tables", version: 1, partialize: ({ views }) => ({ views }) },
  ),
)
