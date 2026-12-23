import { useTranslation } from "react-i18next"
import { ComboField } from "@/components/ui"
import { useFolder } from "@/services/catalogs/catalogs.hook"

/** The paths of the folders in the folder `path` of a catalog. */
function useFolderPaths(catalog: string, path: string): string[] {
  const pages = useFolder(catalog, path).data?.pages ?? []
  return pages.flatMap((page) => page.folders).map(({ name }) => (path ? `${path}/${name}` : name))
}

/** A folder of a catalog: one that is there, or a new one that is typed. */
export function CatalogFolderField({
  catalog,
  value,
  change,
}: {
  catalog: string
  value: string
  change: (folder: string) => void
}) {
  const { t } = useTranslation()
  const above = value.includes("/") ? value.slice(0, value.lastIndexOf("/")) : ""
  const beside = useFolderPaths(catalog, above)
  // The folders in the one that is chosen follow it.
  const chosen = beside.indexOf(value)
  const below = useFolderPaths(catalog, chosen < 0 ? above : value)
  const offers = chosen < 0 ? beside : beside.toSpliced(chosen + 1, 0, ...below)
  return (
    <ComboField
      label={t("publishing.file.folder")}
      note={t("publishing.file.folderNote")}
      value={value}
      offers={offers}
      change={change}
    />
  )
}
