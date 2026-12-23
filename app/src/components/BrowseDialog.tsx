import { twMerge } from "tailwind-merge"
import { useState } from "react"
import { useTranslation } from "react-i18next"
import { Button, Field, Icon, Loading, Modal, Problem } from "@/components/ui"
import { useBrowse } from "@/services/paths/paths.hook"
import type { PathKind } from "@/services/paths/paths.type"
import { fileName } from "@/utils/format"

const ROW = "flex min-h-control w-full items-center gap-2 px-2 text-start"

/** Shows the folders of the node's machine, to pick a path from. */
export function BrowseDialog({
  kind,
  from,
  name: suggested,
  close,
  choose,
}: {
  kind: PathKind
  /** The path to begin at; the home folder of the node's account when empty. */
  from: string
  name: string
  close: () => void
  choose: (path: string) => void
}) {
  const { t } = useTranslation()
  const [at, setAt] = useState(from)
  const [file, setFile] = useState("")
  const [name, setName] = useState((from && fileName(from.replaceAll("\\", "/"))) || suggested)
  const { data: shown, error, isPending, isPlaceholderData } = useBrowse(at)

  const open = (path: string) => {
    setAt(path)
    setFile("")
  }
  const written = name.trim()
  const taken =
    kind === "new" && !!shown && [...shown.files, ...shown.folders].some((e) => e.name === written)
  const picked = () => {
    if (!shown || isPlaceholderData) return ""
    if (kind === "folder") return shown.path
    if (kind === "file") return file
    if (!written || taken) return ""
    const { path, separator } = shown
    return path.endsWith(separator) ? path + written : path + separator + written
  }
  const path = picked()

  return (
    <Modal title={t(`browse.${kind}`)} close={close}>
      <div className='flex flex-col gap-3'>
        {shown && (
          <div className='flex items-center gap-2'>
            <Button
              disabled={shown.parent === null}
              onClick={() => shown.parent !== null && open(shown.parent)}
            >
              <Icon name='up' />
              {t("browse.up")}
            </Button>
            <bdi className='min-w-0 flex-1 text-sm break-all'>{shown.path}</bdi>
          </div>
        )}
        {isPending && <Loading text={t("browse.loading")} />}
        {error && <Problem>{error.message}</Problem>}
        {shown && (
          <ul
            aria-label={shown.path}
            className={twMerge(
              "h-64 overflow-y-auto border border-line-strong",
              isPlaceholderData && "opacity-60",
            )}
          >
            {shown.folders.map((folder) => (
              <li key={folder.path}>
                <button
                  type='button'
                  className={twMerge(ROW, "hover:bg-paper")}
                  onClick={() => open(folder.path)}
                >
                  <span className='shrink-0 text-accent'>
                    <Icon name='folder' />
                  </span>
                  <bdi className='min-w-0 truncate'>{folder.name}</bdi>
                </button>
              </li>
            ))}
            {kind !== "folder" &&
              shown.files.map((one) => (
                <li key={one.path}>
                  <button
                    type='button'
                    disabled={kind === "new"}
                    aria-pressed={kind === "file" ? one.path === file : undefined}
                    className={twMerge(
                      ROW,
                      kind === "new" ? "text-muted" : "hover:bg-paper",
                      one.path === file && "bg-tint font-semibold",
                    )}
                    onClick={() => setFile(one.path)}
                    onDoubleClick={() => choose(one.path)}
                  >
                    <Icon name='file' />
                    <bdi className='min-w-0 truncate'>{one.name}</bdi>
                  </button>
                </li>
              ))}
            {shown.folders.length + (kind === "folder" ? 0 : shown.files.length) === 0 && (
              <li className='p-2 text-muted'>{t("browse.empty")}</li>
            )}
          </ul>
        )}
        {shown?.more && <p className='text-sm text-muted'>{t("browse.more")}</p>}
        {kind === "new" && (
          <Field
            label={t("browse.name")}
            required
            value={name}
            onChange={(e) => setName(e.target.value)}
            note={taken ? t("browse.taken") : undefined}
          />
        )}
        <div className='flex justify-end gap-2'>
          <Button onClick={close}>{t("common.cancel")}</Button>
          <Button look='main' disabled={!path} onClick={() => choose(path)}>
            {t("publishing.path.choose")}
          </Button>
        </div>
      </div>
    </Modal>
  )
}
