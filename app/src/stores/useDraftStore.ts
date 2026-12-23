import { create } from "zustand"
import { createJSONStorage, persist } from "zustand/middleware"

/** What a person typed in the settings of a node and did not save. */
export interface Drafts {
  /** The text in the field of each option, by its name. */
  options: Record<string, string>
  /** The configuration file as typed, and as it was when they began. */
  file?: { text: string; base: string }
}

interface DraftState {
  /** The drafts for each node, by its address; empty for the node of this page. */
  nodes: Record<string, Drafts>
  change: (node: string, drafts: Drafts) => void
}

export const NO_DRAFTS: Drafts = { options: {} }

/** Kept for this window until it closes, so loading the page again loses nothing. */
export const useDraftStore = create<DraftState>()(
  persist(
    (set) => ({
      nodes: {},
      change: (node, drafts) => set(({ nodes }) => ({ nodes: { ...nodes, [node]: drafts } })),
    }),
    {
      name: "kimquy-drafts",
      version: 1,
      storage: createJSONStorage(() => sessionStorage),
      partialize: ({ nodes }) => ({ nodes }),
    },
  ),
)
