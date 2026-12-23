import { twMerge } from "tailwind-merge"
import { type ReactNode, useState } from "react"
import { useTranslation } from "react-i18next"
import { FileLabel } from "@/components/FileLabel"
import { Button, Icon, Loading, Pill, Problem, td } from "@/components/ui"
import type { Subfolder } from "@/services/catalogs/catalogs.type"
import { fileName, number, size } from "@/utils/format"

/** What is asked of the node a page at a time. */
export interface Pages<Page> {
  data?: { pages: Page[] }
  error: Error | null
  isPending: boolean
  hasNextPage: boolean
  isFetchingNextPage: boolean
  fetchNextPage: () => Promise<unknown>
}

export interface FolderTreeProps<File> {
  /** Asks for what a folder holds, by its path; empty for the top folder. */
  useContents: (path: string) => Pages<{ folders: Subfolder[]; files: File[] }>
  /** The row of a file that is shown in `depth` folders. */
  row: (file: File, depth: number) => ReactNode
  /** Columns of the table; the first is the name. */
  columns: number
  /** The column of the size, counted from 0. */
  sizeAt: number
  /** What can be done with the folder at a path, for the last column. */
  folderAction?: (path: string) => ReactNode
}

/** The rows of a folder, whose folders ask for what they hold once opened. */
export function FolderRows<File>({
  path = "",
  depth = 0,
  ...tree
}: FolderTreeProps<File> & { path?: string; depth?: number }) {
  const pages = tree.useContents(path)
  const shown = pages.data?.pages ?? []
  return (
    <>
      {shown
        .flatMap((page) => page.folders)
        .map((folder) => (
          <FolderRow
            key={folder.name}
            {...tree}
            folder={folder}
            path={path ? `${path}/${folder.name}` : folder.name}
            depth={depth}
          />
        ))}
      {shown.flatMap((page) => page.files).map((file) => tree.row(file, depth))}
      <PagesRow pages={pages} depth={depth} columns={tree.columns} />
    </>
  )
}

function FolderRow<File>({
  folder,
  path,
  depth,
  ...tree
}: FolderTreeProps<File> & { folder: Subfolder; path: string; depth: number }) {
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
        {tree.sizeAt > 1 && <td colSpan={tree.sizeAt - 1} className={td} />}
        <td className={`${td} text-end whitespace-nowrap tabular-nums`}>{size(folder.bytes)}</td>
        <td
          colSpan={tree.columns - tree.sizeAt - 1}
          className={`${td} text-end`}
          // A click on the action leaves the folder as it is.
          onClick={(event) => tree.folderAction && event.stopPropagation()}
        >
          {tree.folderAction?.(path)}
        </td>
      </tr>
      {open && <FolderRows {...tree} path={path} depth={depth + 1} />}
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

/** The name of a file: in `depth` folders, or its whole path when that is left out. */
export function FileCell({ path, depth, note }: { path: string; depth?: number; note?: string }) {
  return (
    <Indent depth={depth ?? 0}>
      {/* In a folder, the room of the arrow puts icons below each other. */}
      <span className={twMerge("block", depth !== undefined && "ps-5.5")}>
        <FileLabel path={path}>
          {depth === undefined ? path : fileName(path)}
          {note && <span className='block text-sm font-normal text-muted'>{note}</span>}
        </FileLabel>
      </span>
    </Indent>
  )
}

/** Says that a page is loading or why it did not, or offers the next one. */
export function PagesRow({
  pages,
  depth,
  columns,
}: {
  pages: Pages<unknown>
  depth: number
  columns: number
}) {
  const { t } = useTranslation()
  if (!pages.error && !pages.isPending && !pages.hasNextPage) return null
  return (
    <tr>
      <td colSpan={columns} className={td}>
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
