import { type FormEvent, useState } from "react"
import { useTranslation } from "react-i18next"
import { FolderChoice } from "@/components/FolderChoice"
import { Button, Field, Loading, Modal, Note, Problem, Select } from "@/components/ui"
import {
  useDeleteFiles,
  useFileListing,
  useMakeFolder,
  useMeasured,
  useMoveFiles,
  useRenameFile,
} from "@/services/files/files.hook"
import type { FileRoot, NotDone } from "@/services/files/files.type"
import { NAMES_SHOWN } from "@/services/publishing/publishing.constant"
import { fileName, leftToRight, size } from "@/utils/format"
import { pathBelow } from "@/utils/paths"
import { useRootName } from "../useRootName"

/** Whether a file or folder may have the name: hidden ones do not show, and a slash parts folders. */
const isName = (name: string) => !!name && !name.startsWith(".") && !/[\\/]/.test(name)

/** Asks for the name of a file or folder. */
function NameDialog({
  title,
  label,
  submit,
  first = "",
  pending,
  error,
  send,
  close,
}: {
  title: string
  label: string
  /** The text of the button that sends the name. */
  submit: string
  /** The name it has. */
  first?: string
  pending: boolean
  error: Error | null
  send: (name: string) => void
  close: () => void
}) {
  const { t } = useTranslation()
  const [name, setName] = useState(first)
  const written = name.trim()
  const ready = isName(written) && written !== first
  const onSubmit = (event: FormEvent) => {
    event.preventDefault()
    if (ready && !pending) send(written)
  }
  return (
    <Modal title={title} close={close}>
      <form onSubmit={onSubmit} className='flex flex-col gap-3'>
        <Field
          label={label}
          required
          value={name}
          onChange={(e) => setName(e.target.value)}
          note={written && !isName(written) ? t("files.badName") : undefined}
        />
        {error && <Problem>{error.message}</Problem>}
        <div className='flex justify-end gap-2'>
          <Button onClick={close}>{t("common.cancel")}</Button>
          <Button type='submit' look='main' disabled={!ready} loading={pending}>
            {submit}
          </Button>
        </div>
      </form>
    </Modal>
  )
}

/** Makes a folder in the one at `at`. */
export function NewFolderDialog({
  root,
  at,
  close,
}: {
  root: string
  at: string
  close: () => void
}) {
  const { t } = useTranslation()
  const { mutate, isPending, error } = useMakeFolder()
  return (
    <NameDialog
      title={t("files.newFolder")}
      label={t("files.folderName")}
      submit={t("files.create")}
      pending={isPending}
      error={error}
      send={(name) =>
        mutate({ root, path: pathBelow(at, name), done: t("files.made") }, { onSuccess: close })
      }
      close={close}
    />
  )
}

/** Gives a file or folder another name. */
export function RenameDialog({
  root,
  path,
  close,
}: {
  root: string
  path: string
  close: () => void
}) {
  const { t } = useTranslation()
  const { mutate, isPending, error } = useRenameFile()
  return (
    <NameDialog
      title={t("files.rename")}
      label={t("files.newName")}
      submit={t("files.rename")}
      first={fileName(path)}
      pending={isPending}
      error={error}
      send={(name) => mutate({ root, path, name, done: t("files.renamed") }, { onSuccess: close })}
      close={close}
    />
  )
}

/** Moves files and folders into another folder, also of another root. */
export function MoveDialog({
  root,
  roots,
  at,
  paths,
  close,
}: {
  root: FileRoot
  roots: FileRoot[]
  /** The folder they are in. */
  at: string
  paths: string[]
  close: () => void
}) {
  const { t } = useTranslation()
  const nameOf = useRootName()
  const { mutate, isPending, error, data: left } = useMoveFiles()
  const [to, setTo] = useState({ root: root.path, folder: at })
  const pages = useFileListing(to.root, to.folder)
  const elsewhere = to.root !== root.path
  const target = roots.find((one) => one.path === to.root)
  if (left?.length) return <LeftDialog title={t("files.move")} left={left} close={close} />
  return (
    <Modal title={t("files.moveTitle")} close={close}>
      <div className='flex flex-col gap-3'>
        <Names paths={paths} />
        {roots.length > 1 && (
          <Select
            label={t("publishing.folder.folder")}
            value={to.root}
            options={roots.map(({ path }) => [path, leftToRight(path)])}
            change={(path) => setTo({ root: path, folder: path === root.path ? at : "" })}
          />
        )}
        <FolderChoice
          at={to.folder}
          open={(folder) => setTo({ ...to, folder })}
          top={to.root}
          pages={pages}
          closed={(path) => !elsewhere && paths.includes(path)}
        />
        {elsewhere && (
          <>
            {root.publishes && <Leaving root={root} />}
            {target?.publishes && (
              <p className='text-sm text-muted'>{t("files.enter", { name: nameOf(target) })}</p>
            )}
          </>
        )}
        {error && <Problem>{error.message}</Problem>}
        <div className='flex justify-end gap-2'>
          <Button onClick={close}>{t("common.cancel")}</Button>
          <Button
            look='main'
            disabled={!pages.data || (!elsewhere && to.folder === at)}
            loading={isPending}
            onClick={() =>
              mutate(
                { root: root.path, paths, to, done: t("files.moved") },
                { onSuccess: (left) => left.length === 0 && close() },
              )
            }
          >
            {t("files.moveHere")}
          </Button>
        </div>
      </div>
    </Modal>
  )
}

/** Deletes files and folders for good, after telling how much that is. */
export function DeleteDialog({
  root,
  paths,
  close,
}: {
  root: FileRoot
  paths: string[]
  close: () => void
}) {
  const { t } = useTranslation()
  const { mutate, isPending, isIdle, error, data: left } = useDeleteFiles()
  // What is being deleted is not counted again.
  const measured = useMeasured(root.path, paths, isIdle)
  if (left?.length) return <LeftDialog title={t("files.delete")} left={left} close={close} />
  const all = measured.data
  return (
    <Modal title={t("files.deleteTitle")} close={close}>
      <div className='flex flex-col gap-3'>
        <Names paths={paths} />
        {measured.error && <Problem>{measured.error.message}</Problem>}
        {measured.isPending && <Loading text={t("files.measuring")} />}
        {all && (
          <p>
            {t("catalog.files.count", { count: all.files })}, {size(all.bytes)}.{" "}
            <strong>{t("files.forGood")}</strong>
          </p>
        )}
        {all && all.published > 0 && <Leaving root={root} total={all.published} />}
        {error && <Problem>{error.message}</Problem>}
        <div className='flex justify-end gap-2'>
          <Button onClick={close}>{t("common.cancel")}</Button>
          <Button
            look='danger'
            disabled={!all}
            loading={isPending}
            onClick={() =>
              mutate(
                { root: root.path, paths, done: t("files.deleted") },
                { onSuccess: (left) => left.length === 0 && close() },
              )
            }
          >
            {t("files.delete")}
          </Button>
        </div>
      </div>
    </Modal>
  )
}

/** The names of what a dialog is about. */
function Names({ paths }: { paths: string[] }) {
  const { t } = useTranslation()
  const more = paths.length - NAMES_SHOWN
  return (
    <ul className='text-sm'>
      {paths.slice(0, NAMES_SHOWN).map((path) => (
        <li key={path} className='wrap-anywhere'>
          <bdi>{fileName(path)}</bdi>
        </li>
      ))}
      {more > 0 && <li className='text-muted'>{t("files.more", { total: more })}</li>}
    </ul>
  )
}

/** What becomes of published files in the catalog when they leave the folder. */
function Leaving({ root, total }: { root: FileRoot; total?: number }) {
  const { t } = useTranslation()
  const name = useRootName()(root)
  const text = t(
    root.publishes?.onDelete === "unpublish" ? "files.leave.unpublish" : "files.leave.keep",
    { name },
  )
  return total === undefined ? (
    <p className='text-sm text-muted'>{text}</p>
  ) : (
    <Note tone='warn' title={t("files.publishedAmong", { total })}>
      <p className='text-sm'>{text}</p>
    </Note>
  )
}

/** What stayed as it was after the rest was done, and why. */
function LeftDialog({ title, left, close }: { title: string; left: NotDone[]; close: () => void }) {
  const { t } = useTranslation()
  return (
    <Modal title={title} close={close}>
      <div className='flex flex-col gap-3'>
        <Note tone='bad' title={t("files.someFailed")}>
          <ul className='max-h-64 overflow-y-auto text-sm'>
            {left.map(({ path, error }) => (
              <li key={path} className='wrap-anywhere'>
                <bdi>{fileName(path)}</bdi>: {error}
              </li>
            ))}
          </ul>
        </Note>
        <div className='flex justify-end'>
          <Button onClick={close}>{t("common.close")}</Button>
        </div>
      </div>
    </Modal>
  )
}
