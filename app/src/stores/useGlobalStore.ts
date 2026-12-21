import { create } from "zustand"

interface GlobalState {
  /** Changed options that wait for the program that runs the node to restart it. */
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
