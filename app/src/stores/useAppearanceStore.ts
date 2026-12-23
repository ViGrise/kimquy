import { create } from "zustand"
import { persist } from "zustand/middleware"
import type { LOCALE } from "@/i18n/constant"

export type Theme = "system" | "light" | "dark"

interface AppearanceState {
  theme: Theme
  language: "system" | LOCALE

  change: (appearance: Partial<Omit<AppearanceState, "change">>) => void
}

/** How the app looks and which language it speaks, kept in this browser or app. */
export const useAppearanceStore = create<AppearanceState>()(
  persist(
    (set) => ({
      theme: "system",
      language: "system",
      change: (appearance) => set(appearance),
    }),
    {
      name: "kimquy-appearance",
      version: 1,
      partialize: ({ theme, language }) => ({ theme, language }),
    },
  ),
)
