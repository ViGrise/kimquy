import { useState } from "react"
import { useTranslation } from "react-i18next"
import { FolderChoice } from "@/components/FolderChoice"
import { Button, Field, Modal } from "@/components/ui"
import { useFolder } from "@/services/catalogs/catalogs.hook"
import type { Catalog } from "@/services/node/node.type"
import { catalogName } from "@/utils/catalog"

/** A folder of a catalog: one picked from those that are there, or a new one that is typed. */
export function CatalogFolderField({
  catalog,
  value,
  change,
}: {
  catalog: Catalog
  value: string
  change: (folder: string) => void
}) {
  const { t } = useTranslation()
  const [picking, setPicking] = useState(false)
  return (
    <div className='flex flex-col gap-1'>
      <div className='flex items-end gap-2'>
        <Field
          label={t("publishing.file.folder")}
          value={value}
          onChange={(e) => change(e.target.value)}
        />
        <Button className='shrink-0' onClick={() => setPicking(true)}>
          {t("publishing.path.browse")}
        </Button>
      </div>
      <span className='text-sm text-muted'>{t("publishing.file.folderNote")}</span>
      {picking && (
        <PickDialog
          catalog={catalog}
          from={value.split("/").filter(Boolean).join("/")}
          close={() => setPicking(false)}
          choose={(folder) => {
            change(folder)
            setPicking(false)
          }}
        />
      )}
    </div>
  )
}

/** Shows the folders of a catalog, one folder at a time, to pick one. */
function PickDialog({
  catalog,
  from,
  close,
  choose,
}: {
  catalog: Catalog
  /** The folder to begin in. */
  from: string
  close: () => void
  choose: (folder: string) => void
}) {
  const { t } = useTranslation()
  const [at, setAt] = useState(from)
  const pages = useFolder(catalog.id, at)
  return (
    <Modal title={t("browse.inCatalog", { name: catalogName(catalog, catalog.id) })} close={close}>
      <div className='flex flex-col gap-3'>
        <FolderChoice at={at} open={setAt} top={t("browse.top")} pages={pages} />
        <div className='flex justify-end gap-2'>
          <Button onClick={close}>{t("common.cancel")}</Button>
          <Button look='main' onClick={() => choose(at)}>
            {t("publishing.path.choose")}
          </Button>
        </div>
      </div>
    </Modal>
  )
}
