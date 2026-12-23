import { useState } from "react"
import { useTranslation } from "react-i18next"
import { FileActions } from "@/components/FileActions"
import { Button, Loading, Panel, PanelTitle, Problem, Table, td, th } from "@/components/ui"
import { useFiles } from "@/services/catalogs/catalogs.hook"
import type { StoredFile } from "@/services/catalogs/catalogs.type"
import type { Catalog } from "@/services/node/node.type"
import { license, size } from "@/utils/format"
import { RemoveFileDialog } from "./dialogs"

/** The files a catalog lists. */
export function Files({ catalog }: { catalog: Catalog }) {
  const { t } = useTranslation()
  const pages = useFiles(catalog.id)
  if (pages.error) return <Problem>{pages.error.message}</Problem>
  if (!pages.data) {
    return (
      <Panel>
        <Loading text={t("catalog.files.loading")} />
      </Panel>
    )
  }
  const files = pages.data.pages.flatMap((page) => page.files)
  return (
    <Panel>
      <PanelTitle note={t("catalog.files.count", { count: catalog.entries })}>
        {t("catalog.files.title")}
      </PanelTitle>
      {files.length === 0 ? (
        <p className='text-muted'>{t("catalog.files.none")}</p>
      ) : (
        <Table minWidth={760} label={t("catalog.files.title")}>
          <thead>
            <tr>
              <th scope='col' className={`${th} w-[38%]`}>
                {t("explore.column.file")}
              </th>
              <th scope='col' className={th}>
                {t("explore.column.license")}
              </th>
              <th scope='col' className={`${th} text-right`}>
                {t("explore.column.size")}
              </th>
              <th scope='col' className={th}>
                {t("catalog.files.where")}
              </th>
              <th scope='col' className={`${th} text-right`}>
                {t("explore.column.read")}
              </th>
            </tr>
          </thead>
          <tbody>
            {files.map((file) => (
              <FileRow key={file.content} file={file} catalog={catalog} />
            ))}
          </tbody>
        </Table>
      )}
      {pages.hasNextPage && (
        <div className='mt-3'>
          <Button loading={pages.isFetchingNextPage} onClick={() => void pages.fetchNextPage()}>
            {t("catalog.files.more")}
          </Button>
        </div>
      )}
    </Panel>
  )
}

function FileRow({ file, catalog }: { file: StoredFile; catalog: Catalog }) {
  const { t } = useTranslation()
  const [removing, setRemoving] = useState(false)
  return (
    <tr>
      <th scope='row' className={`${td} text-left font-semibold wrap-anywhere`}>
        {file.path}
      </th>
      <td className={td}>{license(file.license)}</td>
      <td className={`${td} text-right whitespace-nowrap tabular-nums`}>{size(file.size)}</td>
      <td className={`${td} text-muted`}>{t(`catalog.files.held.${file.held}`)}</td>
      <td className={`${td} text-right`}>
        <span className='inline-flex gap-1.5'>
          <FileActions content={file.content} path={file.path} />
          {catalog.published && (
            <Button onClick={() => setRemoving(true)}>{t("catalog.remove.open")}</Button>
          )}
        </span>
        {removing && (
          <RemoveFileDialog catalog={catalog.id} file={file} close={() => setRemoving(false)} />
        )}
      </td>
    </tr>
  )
}
