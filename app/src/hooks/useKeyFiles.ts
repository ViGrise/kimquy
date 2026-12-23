import { useClient } from "@/providers/ClientProvider"
import { asFileName } from "@/utils/files"

/**
 * How key files travel between the person and the node: `dialog` with the
 * dialogs of the system, where the node runs on this computer; `transfer`
 * through this page; `path` on the node's machine alone, where others could
 * read them on the way.
 */
export type KeyWay = "dialog" | "transfer" | "path"

/** A file made for the person, in base64. */
export interface MadeFile {
  name: string
  data: string
}

export function useKeyFiles() {
  const { pick, keep } = useClient()
  const way: KeyWay = pick ? "dialog" : keep ? "transfer" : "path"
  return {
    way,
    /**
     * Where the node writes a new file called `name`: a path chosen or
     * `typed`; undefined to get the file in the answer; null when the person
     * chose none.
     */
    place: async (name: string, typed: string): Promise<string | undefined | null> => {
      if (pick) return pick("new", asFileName(name))
      return way === "path" ? typed.trim() : undefined
    },
    /** Saves files from an answer on this computer. */
    save: async (files: MadeFile[]) => {
      for (const { name, data } of files) await keep?.(asFileName(name), data)
    },
  }
}
