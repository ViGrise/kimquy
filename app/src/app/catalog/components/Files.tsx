import { memo, useState } from "react"
import { useTranslation } from "react-i18next"
import { FileActions } from "@/components/FileActions"
import { FileCell, FolderRows, PagesRow } from "@/components/FolderTree"
import { takesFiles } from "@/components/PublishButtons"
import { FileDialog } from "@/components/PublishDialogs"
import { Button, Panel, PanelTitle, Segmented, Table, td, th, thEnd } from "@/components/ui"
import { useFiles, useFolder } from "@/services/catalogs/catalogs.hook"
import type { StoredFile } from "@/services/catalogs/catalogs.type"
import type { Catalog } from "@/services/node/node.type"
import { useLayoutStore } from "@/stores/useLayoutStore"
import { license, size } from "@/utils/format"
import { RemoveFileDialog } from "./dialogs"

const COLUMNS = 5

/** The files a catalog lists, in their folders or as one list. */
export function Files({ catalog }: { catalog: Catalog }) {
  const { t } = useTranslation()
  const view = useLayoutStore((state) => state.fileView)
  const change = useLayoutStore((state) => state.change)
  const [into, setInto] = useState<string>()
  return (
    <Panel>
      <div className='flex flex-wrap items-start justify-between gap-x-3'>
        <PanelTitle note={t("catalog.files.count", { count: catalog.entries })}>
          {t("catalog.files.title")}
        </PanelTitle>
        {catalog.entries > 0 && (
          <div className='mb-2.5'>
            <Segmented
              label={t("catalog.files.view.label")}
              value={view}
              options={[
                ["tree", t("catalog.files.view.tree")],
                ["list", t("catalog.files.view.list")],
              ]}
              change={(fileView) => change({ fileView })}
            />
          </div>
        )}
      </div>
      {catalog.entries === 0 ? (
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
              <th scope='col' className={thEnd}>
                {t("explore.column.size")}
              </th>
              <th scope='col' className={th}>
                {t("catalog.files.where")}
              </th>
              <th scope='col' className={thEnd}>
                {t("explore.column.read")}
              </th>
            </tr>
          </thead>
          <tbody>
            {view === "tree" ? (
              <FolderRows
                columns={COLUMNS}
                sizeAt={2}
                useContents={(path) => useFolder(catalog.id, path)}
                folderAction={
                  takesFiles(catalog)
                    ? (path) => (
                        <Button onClick={() => setInto(path)}>
                          {t("catalog.files.publishHere")}
                        </Button>
                      )
                    : undefined
                }
                row={(file, depth) => (
                  <FileRow
                    key={file.content}
                    file={file}
                    catalog={catalog.id}
                    published={catalog.published}
                    depth={depth}
                  />
                )}
              />
            ) : (
              <ListRows catalog={catalog} />
            )}
          </tbody>
        </Table>
      )}
      {into !== undefined && (
        <FileDialog catalogs={[catalog]} folder={into} close={() => setInto(undefined)} />
      )}
    </Panel>
  )
}

function ListRows({ catalog }: { catalog: Catalog }) {
  const pages = useFiles(catalog.id)
  return (
    <>
      {pages.data?.pages
        .flatMap((page) => page.files)
        .map((file) => (
          <FileRow
            key={file.content}
            file={file}
            catalog={catalog.id}
            published={catalog.published}
          />
        ))}
      <PagesRow pages={pages} depth={0} columns={COLUMNS} />
    </>
  )
}

/**
 * A file of a catalog. A list holds thousands of them, so a row is drawn again
 * only when its own file changes.
 */
const FileRow = memo(function FileRow({
  file,
  catalog,
  published,
  depth,
}: {
  file: StoredFile
  /** The catalog's ID, which stays the same while other things of it change. */
  catalog: string
  published: boolean
  /** How many folders it is shown in; its whole path is shown when left out. */
  depth?: number
}) {
  const { t } = useTranslation()
  const [removing, setRemoving] = useState(false)
  return (
    <tr>
      <th scope='row' className={`${td} text-start font-semibold wrap-anywhere`}>
        <FileCell path={file.path} depth={depth} />
      </th>
      <td className={td}>{license(file.license)}</td>
      <td className={`${td} text-end whitespace-nowrap tabular-nums`}>{size(file.size)}</td>
      <td className={`${td} text-muted`}>{t(`catalog.files.held.${file.held}`)}</td>
      <td className={`${td} text-end`}>
        <span className='inline-flex gap-1.5'>
          <FileActions content={file.content} path={file.path} size={file.size} />
          {published && (
            <Button onClick={() => setRemoving(true)}>{t("catalog.remove.open")}</Button>
          )}
        </span>
        {removing && (
          <RemoveFileDialog catalog={catalog} file={file} close={() => setRemoving(false)} />
        )}
      </td>
    </tr>
  )
})
