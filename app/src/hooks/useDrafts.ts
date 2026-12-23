import { useClient } from "@/providers/ClientProvider"
import { type Drafts, NO_DRAFTS, useDraftStore } from "@/stores/useDraftStore"

/** What is typed and not saved in the settings of the node shown. */
export function useDrafts() {
  const node = useClient().remote ?? ""
  const drafts = useDraftStore((state) => state.nodes[node]) ?? NO_DRAFTS
  // Read when it is called, so changes that follow each other all count.
  const change = (next: (drafts: Drafts) => Drafts) => {
    const { nodes, change: keep } = useDraftStore.getState()
    keep(node, next(nodes[node] ?? NO_DRAFTS))
  }
  return {
    drafts,
    /** Keeps the text typed for an option; undefined once it is saved or as before. */
    setOption: (name: string, text: string | undefined) =>
      change(({ options: { [name]: _, ...others }, ...rest }) => ({
        ...rest,
        options: text === undefined ? others : { ...others, [name]: text },
      })),
    setFile: (file: Drafts["file"]) => change(({ options }) => ({ options, file })),
    clear: () => change(() => NO_DRAFTS),
  }
}
