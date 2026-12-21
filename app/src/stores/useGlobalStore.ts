import { create } from "zustand"

interface GlobalState {
  /** Options whose value differs from the one the running node started with. */
  waitingForRestart: string[]

  wait: (options: string[]) => void
  clearWaiting: () => void
}

export const useGlobalStore = create<GlobalState>()((set) => ({
  waitingForRestart: [],
  wait: (options) => set({ waitingForRestart: options }),
  clearWaiting: () => set({ waitingForRestart: [] }),
}))
