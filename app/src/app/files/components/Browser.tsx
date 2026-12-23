import { type ReactNode, useEffect, useId, useRef, useState } from "react"
import toast from "react-hot-toast"
import { useTranslation } from "react-i18next"
import { Link } from "react-router"
import { DropSign } from "@/components/DropToPublish"
import { AddFilesDialog } from "@/components/PublishDialogs"
import {
  ActionButton,
  Button,
  type Column,
  DataTable,
  Empty,
  Icon,
  IconLabel,
  Loading,
  Pill,
  Problem,
} from "@/components/ui"
import { filesPath } from "@/config/router"
import { useFileDrop } from "@/hooks/useFileDrop"
import { AS_IS } from "@/i18n"
import { useClient } from "@/providers/ClientProvider"
import { useFileListing } from "@/services/files/files.hook"
import type { FileEntry, FileRoot, FolderEntry } from "@/services/files/files.type"
import type { Chosen } from "@/services/uploads/uploads.type"
import { fileIcon, isViewed } from "@/utils/fileType"
import { ago, size } from "@/utils/format"
import { lastName, pathBelow } from "@/utils/paths"
import { DeleteDialog, MoveDialog, NewFolderDialog, RenameDialog } from "./dialogs"

/** A folder or a file of the folder that is shown. */
type Row = FolderEntry & { path: string; file: FileEntry | null }

const isFolder = (row: Row) => !row.file

type Asked =
  | { kind: "newFolder" }
  | { kind: "add"; files?: Chosen[] }
  // What is picked changes as soon as something moved, while the dialog tells how it ended.
  | { kind: "rename"; path: string }
  | { kind: "move" | "delete"; paths: string[] }

/** What the folder at `at` in `root` holds, and what can be done with it. */
export function Browser({ root, roots, at }: { root: FileRoot; roots: FileRoot[]; at: string }) {
  const { t } = useTranslation()
  const client = useClient()
  const { data, error, isPending, hasNextPage, isFetchingNextPage, fetchNextPage } = useFileListing(
    root.path,
    at,
  )
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set())
  const [asked, setAsked] = useState<Asked>()
  const over = useFileDrop(error ? undefined : (files) => setAsked({ kind: "add", files }), {
    page: true,
  })

  const rows = [
    ...(data?.pages.flatMap((page) => page.folders) ?? []).map((folder) => ({
      ...folder,
      file: null,
    })),
    ...(data?.pages.flatMap((page) => page.files) ?? []).map((file) => ({ ...file, file })),
  ].map((one): Row => ({ ...one, path: pathBelow(at, one.name) }))
  // What left the folder meanwhile is no longer picked.
  const chosen = rows.filter((row) => picked.has(row.path))
  const paths = chosen.map((row) => row.path)
  const only = chosen.length === 1 ? chosen[0] : undefined
  const toggle = (path: string) =>
    setPicked((before) => {
      const next = new Set(before)
      if (!next.delete(path)) next.add(path)
      return next
    })
  const close = () => setAsked(undefined)

  const columns: Column<Row>[] = [
    {
      id: "name",
      name: t("files.column.name"),
      value: (row) => row.name,
      cell: (row) => (
        <Name row={row} root={root.path} picked={picked.has(row.path)} toggle={toggle} />
      ),
      className: "w-[55%]",
    },
    {
      id: "size",
      name: t("transfers.column.size"),
      number: true,
      value: (row) => row.file?.size,
      cell: ({ file }) => (file ? size(file.size) : "–"),
    },
    {
      id: "changed",
      name: t("files.column.changed"),
      number: true,
      value: (row) => row.changed,
      cell: ({ changed }) =>
        changed === null ? (
          "–"
        ) : (
          <time dateTime={new Date(changed * 1000).toISOString()}>{ago(changed)}</time>
        ),
    },
    ...(root.publishes
      ? [
          {
            id: "published",
            name: t("files.column.published"),
            value: ({ file }: Row) => file && Number(!!file.content),
            cell: ({ file }: Row) =>
              file?.content && <Pill tone='good'>{t("files.column.published")}</Pill>,
          },
        ]
      : []),
  ]

  let listing: ReactNode
  if (error && !data) listing = <Problem>{error.message}</Problem>
  else if (isPending) listing = <Loading text={t("browse.loading")} />
  else if (rows.length === 0) {
    listing = (
      <Empty title={t("files.empty")}>
        <p className='text-muted'>{t("upload.drop")}</p>
      </Empty>
    )
  }

  return (
    <>
      <Trail root={root.path} at={at} />
      <div className='flex min-h-0 flex-1 flex-col border border-line bg-surface'>
        <div className='flex flex-wrap items-start gap-1.5 border-b border-line px-3.5 py-2'>
          <PickAll
            picked={chosen.length}
            all={rows.length}
            change={(all) => setPicked(new Set(all ? rows.map((row) => row.path) : []))}
          />
          <Button disabled={!!error} onClick={() => setAsked({ kind: "add" })}>
            {t("upload.addFiles")}
          </Button>
          <Button disabled={!!error} onClick={() => setAsked({ kind: "newFolder" })}>
            {t("files.newFolder")}
          </Button>
          {only && (
            <>
              {client.openFolderFile && only.file && isViewed(only.name) && (
                <ActionButton action={async () => client.openFolderFile?.(root.path, only.path)}>
                  {t("common.file.open")}
                </ActionButton>
              )}
              {client.showFolderFile && (
                <ActionButton action={async () => client.showFolderFile?.(root.path, only.path)}>
                  {t("files.show")}
                </ActionButton>
              )}
              {only.file && (
                <ActionButton
                  action={async () => {
                    const saved = await client.saveFolderFile(root.path, only.path)
                    if (saved && client.openFolderFile)
                      toast.success(t("files.saved", { name: only.name, ...AS_IS }))
                  }}
                >
                  {t(client.openFolderFile ? "common.file.save" : "common.file.download")}
                </ActionButton>
              )}
              <Button onClick={() => setAsked({ kind: "rename", path: only.path })}>
                {t("files.rename")}
              </Button>
            </>
          )}
          {chosen.length > 0 && (
            <>
              <Button onClick={() => setAsked({ kind: "move", paths })}>{t("files.move")}</Button>
              <Button look='danger' onClick={() => setAsked({ kind: "delete", paths })}>
                {t("files.delete")}
              </Button>
            </>
          )}
        </div>
        {listing ? (
          <div className='p-panel'>{listing}</div>
        ) : (
          <>
            <DataTable
              fill
              id='folder-files'
              label={at ? lastName(at) : root.path}
              columns={columns}
              rows={rows}
              rowKey={(row) => row.path}
              lead={isFolder}
              minWidth={560}
            />
            {(hasNextPage || error) && (
              <div className='flex items-center gap-3 border-t border-line px-3.5 py-2'>
                {error && <Problem>{error.message}</Problem>}
                <Button loading={isFetchingNextPage} onClick={() => void fetchNextPage()}>
                  {t("catalog.files.more")}
                </Button>
              </div>
            )}
          </>
        )}
      </div>
      {over && <DropSign />}
      {asked?.kind === "add" && (
        <AddFilesDialog
          to={
            root.publishes
              ? { publishFolder: { path: root.path, folder: at } }
              : { folder: { path: root.path, folder: at } }
          }
          files={asked.files}
          close={close}
        />
      )}
      {asked?.kind === "newFolder" && <NewFolderDialog root={root.path} at={at} close={close} />}
      {asked?.kind === "rename" && (
        <RenameDialog root={root.path} path={asked.path} close={close} />
      )}
      {asked?.kind === "move" && (
        <MoveDialog root={root} roots={roots} at={at} paths={asked.paths} close={close} />
      )}
      {asked?.kind === "delete" && <DeleteDialog root={root} paths={asked.paths} close={close} />}
    </>
  )
}

/** The folders on the way to the one that is shown, each a link to it. */
function Trail({ root, at }: { root: string; at: string }) {
  const { t } = useTranslation()
  const names = at.split("/").filter(Boolean)
  const steps = [
    { name: lastName(root), path: "" },
    ...names.map((name, i) => ({ name, path: names.slice(0, i + 1).join("/") })),
  ]
  return (
    <nav aria-label={t("files.trail")}>
      <ol className='flex flex-wrap items-center gap-x-1'>
        {steps.map(({ name, path }, i) => {
          const last = i === steps.length - 1
          return (
            <li key={path} className='flex min-w-0 items-center gap-1'>
              {i > 0 && (
                <span className='-rotate-90 text-muted rtl:rotate-90'>
                  <Icon name='chevron' size={14} />
                </span>
              )}
              {last ? (
                <bdi aria-current='location' className='font-semibold wrap-anywhere'>
                  {name}
                </bdi>
              ) : (
                <Link
                  to={filesPath(root, path)}
                  className='inline-flex min-h-6 items-center font-semibold wrap-anywhere text-accent'
                >
                  <bdi>{name}</bdi>
                </Link>
              )}
            </li>
          )
        })}
      </ol>
    </nav>
  )
}

/** Picks everything that is shown, or nothing, and tells how much is picked. */
function PickAll({
  picked,
  all,
  change,
}: {
  picked: number
  all: number
  change: (all: boolean) => void
}) {
  const { t } = useTranslation()
  const box = useRef<HTMLInputElement>(null)
  const some = picked > 0 && picked < all
  useEffect(() => {
    if (box.current) box.current.indeterminate = some
  }, [some])
  return (
    <label className='flex min-h-control items-center gap-2 pe-2 text-sm font-semibold tabular-nums'>
      <input
        ref={box}
        type='checkbox'
        disabled={all === 0}
        checked={picked > 0 && !some}
        onChange={() => change(picked < all)}
        className='size-4 shrink-0 accent-accent'
      />
      {picked > 0 ? t("files.selected", { total: picked }) : t("files.selectAll")}
    </label>
  )
}

/** A name that opens a folder, or picks a file, after the box that picks either. */
function Name({
  row,
  root,
  picked,
  toggle,
}: {
  row: Row
  root: string
  picked: boolean
  toggle: (path: string) => void
}) {
  const id = useId()
  return (
    <span className='flex items-center gap-2.5'>
      <input
        id={id}
        type='checkbox'
        aria-label={row.name}
        checked={picked}
        onChange={() => toggle(row.path)}
        className='size-4 shrink-0 accent-accent'
      />
      <IconLabel icon={row.file ? fileIcon(row.name) : "folder"}>
        {row.file ? (
          <label htmlFor={id} className='flex min-h-6 items-center'>
            {row.name}
          </label>
        ) : (
          <Link
            to={filesPath(root, row.path)}
            className='inline-flex min-h-6 items-center hover:text-accent'
          >
            {row.name}
          </Link>
        )}
      </IconLabel>
    </span>
  )
}
