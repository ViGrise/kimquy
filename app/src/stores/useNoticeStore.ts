import { create } from "zustand"
import { persist } from "zustand/middleware"

interface NoticeState {
  /** When the person was last told of each weak catalog, in milliseconds. */
  weak: Record<string, number>
  /** The newest release they were told of. */
  release: string | null

  change: (notices: Partial<Omit<NoticeState, "change">>) => void
}

/** What the system already told the person, kept in this app. */
export const useNoticeStore = create<NoticeState>()(
  persist(
    (set) => ({
      weak: {},
      release: null,
      change: (notices) => set(notices),
    }),
    {
      name: "kimquy-notices",
      version: 1,
      partialize: ({ weak, release }) => ({ weak, release }),
    },
  ),
)
