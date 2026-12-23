import { create } from "zustand"
import { persist } from "zustand/middleware"

export type Theme = "system" | "light" | "dark"

interface AppearanceState {
  theme: Theme

  change: (appearance: Partial<Omit<AppearanceState, "change">>) => void
}

/** How the app looks, kept in this browser or app. */
export const useAppearanceStore = create<AppearanceState>()(
  persist(
    (set) => ({
      theme: "system",
      change: (appearance) => set(appearance),
    }),
    {
      name: "kimquy-appearance",
      version: 1,
      partialize: ({ theme }) => ({ theme }),
    },
  ),
)
