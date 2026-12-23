import { twMerge } from "tailwind-merge"
import { type ReactNode, useState } from "react"
import { useTranslation } from "react-i18next"
import { FileActions } from "@/components/FileActions"
import { FileLabel } from "@/components/FileLabel"
import {
  Button,
  Icon,
  Loading,
  Panel,
  PanelTitle,
  Pill,
  Problem,
  Segmented,
  Table,
  td,
  th,
} from "@/components/ui"
import { useFiles, useFolder } from "@/services/catalogs/catalogs.hook"
import type { StoredFile, Subfolder } from "@/services/catalogs/catalogs.type"
import type { Catalog } from "@/services/node/node.type"
import { useLayoutStore } from "@/stores/useLayoutStore"
import { fileName, license, number, size } from "@/utils/format"
import { RemoveFileDialog } from "./dialogs"

const COLUMNS = 5

/** The files a catalog lists, in their folders or as one list. */
export function Files({ catalog }: { catalog: Catalog }) {
  const { t } = useTranslation()
  const view = useLayoutStore((state) => state.fileView)
  const change = useLayoutStore((state) => state.change)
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
              <th scope='col' className={`${th} text-end`}>
                {t("explore.column.size")}
              </th>
              <th scope='col' className={th}>
                {t("catalog.files.where")}
              </th>
              <th scope='col' className={`${th} text-end`}>
                {t("explore.column.read")}
              </th>
            </tr>
          </thead>
          <tbody>
            {view === "tree" ? (
              <FolderRows catalog={catalog} path='' depth={0} />
            ) : (
              <ListRows catalog={catalog} />
            )}
          </tbody>
        </Table>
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
          <FileRow key={file.content} file={file} catalog={catalog} />
        ))}
      <PagesRow pages={pages} depth={0} />
    </>
  )
}

/** What a folder holds, asked of the node once the folder is open. */
function FolderRows({ catalog, path, depth }: { catalog: Catalog; path: string; depth: number }) {
  const pages = useFolder(catalog.id, path)
  const shown = pages.data?.pages ?? []
  return (
    <>
      {shown
        .flatMap((page) => page.folders)
        .map((folder) => (
          <FolderRow
            key={folder.name}
            folder={folder}
            catalog={catalog}
            path={path ? `${path}/${folder.name}` : folder.name}
            depth={depth}
          />
        ))}
      {shown
        .flatMap((page) => page.files)
        .map((file) => (
          <FileRow key={file.content} file={file} catalog={catalog} depth={depth} />
        ))}
      <PagesRow pages={pages} depth={depth} />
    </>
  )
}

function FolderRow({
  folder,
  catalog,
  path,
  depth,
}: {
  folder: Subfolder
  catalog: Catalog
  path: string
  depth: number
}) {
  const [open, setOpen] = useState(false)
  const toggle = () => setOpen(!open)
  return (
    <>
      <tr onClick={toggle} className='cursor-pointer hover:bg-paper'>
        <th scope='row' className={`${td} text-start font-semibold`}>
          <Indent depth={depth}>
            <button
              type='button'
              aria-expanded={open}
              onClick={(event) => {
                event.stopPropagation()
                toggle()
              }}
              className='inline-flex min-h-6 items-center gap-2 text-start wrap-anywhere'
            >
              <span className={twMerge("shrink-0", !open && "-rotate-90 rtl:rotate-90")}>
                <Icon name='chevron' size={14} />
              </span>
              <span className='shrink-0 text-muted'>
                <Icon name={open ? "folderOpen" : "folder"} />
              </span>
              {folder.name}
              <Pill tone='neutral'>{number(folder.files)}</Pill>
            </button>
          </Indent>
        </th>
        <td className={td} />
        <td className={`${td} text-end whitespace-nowrap tabular-nums`}>{size(folder.bytes)}</td>
        <td className={td} />
        <td className={td} />
      </tr>
      {open && <FolderRows catalog={catalog} path={path} depth={depth + 1} />}
    </>
  )
}

/** Moves a name in by the folders it is in. */
function Indent({ depth, children }: { depth: number; children: ReactNode }) {
  return (
    <span className='block' style={{ paddingInlineStart: depth * 22 }}>
      {children}
    </span>
  )
}

/** Says that a page is loading or why it did not, or offers the next one. */
function PagesRow({
  pages,
  depth,
}: {
  pages: Pick<
    ReturnType<typeof useFiles>,
    "error" | "isPending" | "hasNextPage" | "isFetchingNextPage"
  > & { fetchNextPage: () => Promise<unknown> }
  depth: number
}) {
  const { t } = useTranslation()
  if (!pages.error && !pages.isPending && !pages.hasNextPage) return null
  return (
    <tr>
      <td colSpan={COLUMNS} className={td}>
        <Indent depth={depth}>
          {pages.error ? (
            <Problem>{pages.error.message}</Problem>
          ) : pages.isPending ? (
            <Loading text={t("catalog.files.loading")} />
          ) : (
            <Button loading={pages.isFetchingNextPage} onClick={() => void pages.fetchNextPage()}>
              {t("catalog.files.more")}
            </Button>
          )}
        </Indent>
      </td>
    </tr>
  )
}

function FileRow({
  file,
  catalog,
  depth,
}: {
  file: StoredFile
  catalog: Catalog
  /** How many folders it is shown in; its whole path is shown when left out. */
  depth?: number
}) {
  const { t } = useTranslation()
  const [removing, setRemoving] = useState(false)
  return (
    <tr>
      <th scope='row' className={`${td} text-start font-semibold wrap-anywhere`}>
        <Indent depth={depth ?? 0}>
          {/* In a folder, the room of the arrow puts icons below each other. */}
          <span className={twMerge("block", depth !== undefined && "ps-5.5")}>
            <FileLabel path={file.path}>
              {depth === undefined ? file.path : fileName(file.path)}
            </FileLabel>
          </span>
        </Indent>
      </th>
      <td className={td}>{license(file.license)}</td>
      <td className={`${td} text-end whitespace-nowrap tabular-nums`}>{size(file.size)}</td>
      <td className={`${td} text-muted`}>{t(`catalog.files.held.${file.held}`)}</td>
      <td className={`${td} text-end`}>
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
