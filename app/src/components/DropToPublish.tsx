import { useState } from "react"
import { useTranslation } from "react-i18next"
import { matchPath, useLocation } from "react-router"
import { takesFiles } from "@/components/PublishButtons"
import { FileDialog } from "@/components/PublishDialogs"
import { ROUTER } from "@/config/router"
import { useFileDrop } from "@/hooks/useFileDrop"
import type { Catalog } from "@/services/node/node.type"
import type { Chosen } from "@/services/uploads/uploads.type"

/**
 * Publishes files that are dropped on a page: in the catalog it shows, or in
 * one the person picks where it shows none of their own.
 */
export function DropToPublish({ catalogs }: { catalogs: Catalog[] }) {
  const { t } = useTranslation()
  const { pathname } = useLocation()
  const [files, setFiles] = useState<Chosen[]>()
  const own = catalogs.filter(takesFiles)
  const id = matchPath(`${ROUTER.CATALOG}/*`, pathname)?.params.id
  const shown = own.filter((catalog) => catalog.id === id)
  const over = useFileDrop(own.length > 0 ? setFiles : undefined, { page: true })
  if (files) {
    return (
      <FileDialog
        catalogs={shown.length > 0 ? shown : own}
        files={files}
        close={() => setFiles(undefined)}
      />
    )
  }
  if (!over) return null
  return (
    <div className='pointer-events-none fixed inset-2 z-50 grid place-items-center border-2 border-dashed border-forest-500 bg-tint/90'>
      <strong className='font-display text-xl text-accent-strong'>{t("upload.drop")}</strong>
    </div>
  )
}
