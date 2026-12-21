import { create } from "zustand"

interface GlobalState {
  /** Changed options that wait until the node is restarted. */
  waitingForRestart: string[]

  wait: (options: string[]) => void
  clearWaiting: () => void
}

export const useGlobalStore = create<GlobalState>()((set) => ({
  waitingForRestart: [],
  wait: (options) =>
    set((state) => ({ waitingForRestart: [...new Set([...state.waitingForRestart, ...options])] })),
  clearWaiting: () => set({ waitingForRestart: [] }),
}))
