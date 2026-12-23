import { useState } from "react"
import { useTranslation } from "react-i18next"
import { Button } from "@/components/ui"
import type { Catalog } from "@/services/node/node.type"
import { CatalogDialog, FileDialog, FolderDialog } from "./PublishDialogs"

/** Whether files can be published in `catalog` from this node. */
export const takesFiles = (catalog: Catalog) => catalog.published && catalog.kind === "content"

type Look = "main" | "plain"

/** Creates a catalog and opens its page. */
export function CreateCatalogButton({ look }: { look?: Look }) {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)
  return (
    <>
      <Button look={look} onClick={() => setOpen(true)}>
        {t("publishing.catalog.title")}
      </Button>
      {open && <CatalogDialog close={() => setOpen(false)} />}
    </>
  )
}

/** Publishes a file in one of `catalogs`; without any, it begins with creating one. */
export function PublishFileButton({ catalogs, look }: { catalogs: Catalog[]; look?: Look }) {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)
  const own = catalogs.filter(takesFiles)
  const close = () => setOpen(false)
  return (
    <>
      <Button look={look} onClick={() => setOpen(true)}>
        {t("publishing.file.title")}
      </Button>
      {open &&
        (own.length > 0 ? (
          <FileDialog catalogs={own} close={close} />
        ) : (
          <CatalogDialog first close={close} />
        ))}
    </>
  )
}

/** Adds a publish folder to one of `catalogs`; without any, it begins with creating one. */
export function PublishFolderButton({ catalogs }: { catalogs: Catalog[] }) {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)
  const own = catalogs.filter(takesFiles)
  const close = () => setOpen(false)
  return (
    <>
      <Button onClick={() => setOpen(true)}>{t("publishing.folder.title")}</Button>
      {open &&
        (own.length > 0 ? (
          <FolderDialog catalogs={own} close={close} />
        ) : (
          <CatalogDialog first close={close} />
        ))}
    </>
  )
}
