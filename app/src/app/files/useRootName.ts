import type { FileRoot } from "@/services/files/files.type"
import { useNode } from "@/services/node/node.hook"
import { catalogName } from "@/utils/catalog"

/** Tells the name of the catalog that the files of a folder are published in; null for none. */
export function useRootName() {
  const { overview } = useNode()
  return ({ publishes }: FileRoot): string | null => {
    if (!publishes) return null
    const { catalog, name } = publishes
    return (
      name ??
      catalogName(
        overview.catalogs.find((one) => one.id === catalog),
        catalog,
      )
    )
  }
}
