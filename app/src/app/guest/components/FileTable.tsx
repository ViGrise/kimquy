import { type ReactNode, memo, useState } from "react"
import { useTranslation } from "react-i18next"
import { FileViewer } from "@/components/FileViewer"
import { FileCell } from "@/components/FolderTree"
import { Button, Icon, Table, buttonClassName, td, th, thEnd } from "@/components/ui"
import { useGuestClient } from "@/providers/GuestProvider"
import { readFile } from "@/services/common/client"
import type { GuestFile } from "@/services/guest/guest.type"
import { license, size } from "@/utils/format"
import { viewOf } from "@/utils/viewer"

/** Columns of the table, and the one of the size. */
export const COLUMNS = { columns: 3, sizeAt: 1 }

/** Files with what a guest may do with them, narrow enough for a phone. */
export function FileTable({ children }: { children: ReactNode }) {
  const { t } = useTranslation()
  return (
    <Table minWidth={320} nameWidth={190} label={t("catalog.files.title")}>
      <thead>
        <tr>
          <th scope='col' className={`${th} w-[60%]`}>
            {t("explore.column.file")}
          </th>
          <th scope='col' className={thEnd}>
            {t("explore.column.size")}
          </th>
          <th scope='col' className={thEnd}>
            <span className='max-md:sr-only'>{t("common.file.download")}</span>
          </th>
        </tr>
      </thead>
      <tbody>{children}</tbody>
    </Table>
  )
}

/** A file, drawn again only when it changes, since a list may hold thousands. */
export const FileRow = memo(function FileRow({ file, depth }: { file: GuestFile; depth?: number }) {
  const { t } = useTranslation()
  const client = useGuestClient()
  const view = viewOf(file.path, file.size)
  const [shown, setShown] = useState(false)
  // The license of a file, with the credit it asks to show.
  const rights = [license(file.license), file.attribution].filter(Boolean).join(" · ")
  return (
    <tr>
      <th scope='row' className={`${td} text-start font-semibold wrap-anywhere`}>
        <FileCell path={file.path} depth={depth} note={rights} />
      </th>
      <td className={`${td} text-end whitespace-nowrap tabular-nums`}>{size(file.size)}</td>
      <td className={`${td} text-end`}>
        {file.offered ? (
          <span className='inline-flex gap-1.5'>
            {view && <Button onClick={() => setShown(true)}>{t("common.file.open")}</Button>}
            {view && shown && (
              <FileViewer
                id={`${file.catalog}/${file.content}`}
                path={file.path}
                view={view}
                read={() => readFile(client.address(file))}
                close={() => setShown(false)}
              />
            )}
            <a
              href={client.address(file)}
              download
              aria-label={t("common.file.download")}
              className={buttonClassName()}
            >
              <span className='max-md:hidden'>{t("common.file.download")}</span>
              <span className='md:hidden'>
                <Icon name='down' />
              </span>
            </a>
          </span>
        ) : (
          <span className='text-sm text-muted'>{t("catalog.guest.none")}</span>
        )}
      </td>
    </tr>
  )
})
