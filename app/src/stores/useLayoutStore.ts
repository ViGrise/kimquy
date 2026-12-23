import { create } from "zustand"
import { persist } from "zustand/middleware"

interface LayoutState {
  /** Height of the details below the transfers, in pixels; unset for the default. */
  detailsHeight?: number
  detailsFolded: boolean
  groupTransfers: boolean

  change: (layout: Partial<Omit<LayoutState, "change">>) => void
}

/** How the person arranged the pages, kept in this browser or app. */
export const useLayoutStore = create<LayoutState>()(
  persist(
    (set) => ({
      detailsFolded: false,
      groupTransfers: true,
      change: (layout) => set(layout),
    }),
    {
      name: "kimquy-layout",
      version: 1,
      partialize: ({ detailsHeight, detailsFolded, groupTransfers }) => ({
        detailsHeight,
        detailsFolded,
        groupTransfers,
      }),
    },
  ),
)
