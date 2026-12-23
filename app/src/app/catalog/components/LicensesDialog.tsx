import { twMerge } from "tailwind-merge"
import { type ReactNode, useState } from "react"
import { useTranslation } from "react-i18next"
import { LicenseFields, claimOf, useLicenseDraft } from "@/components/LicenseFields"
import { ActionButton, Button, Icon, type IconName, Loading, Modal, Problem } from "@/components/ui"
import { DEFAULT_LICENSE } from "@/services/publishing/publishing.constant"
import { useDeclareLicense, useFolderInside } from "@/services/publishing/publishing.hook"
import type { Folder, FolderFile } from "@/services/publishing/publishing.type"
import { fileIcon } from "@/utils/fileType"
import { license as licenseName } from "@/utils/format"

/** The licenses of what a publish folder holds, folder by folder, to declare others. */
export function LicensesDialog({ folder, close }: { folder: Folder; close: () => void }) {
  const { t } = useTranslation()
  const [at, setAt] = useState("")
  const [picked, setPicked] = useState<string[]>([])
  const [draft, setDraft] = useLicenseDraft(DEFAULT_LICENSE)
  const [replace, setReplace] = useState(false)
  const { data: shown, error, isPending, isPlaceholderData } = useFolderInside(folder.path, at)
  const declare = useDeclareLicense()

  const pathOf = (name: string) => (at ? `${at}/${name}` : name)
  const open = (path: string) => {
    setAt(path)
    setPicked([])
    setReplace(false)
  }
  const whole = picked.includes(at)
  const toggle = (path: string) => {
    if (path === at) setPicked(whole ? [] : [at])
    else setPicked(picked.includes(path) ? picked.filter((p) => p !== path) : [...picked, path])
  }
  const waiting = shown?.files.filter((file) => !file.license) ?? []
  const folders = shown?.folders.filter((one) => picked.includes(pathOf(one.name))) ?? []
  const own = whole ? (shown?.own ?? 0) : folders.reduce((sum, one) => sum + one.own, 0)
  // Whether something was declared for what is picked, which can be dropped.
  const declared = whole
    ? !!at || !!shown?.license || own > 0
    : folders.some((one) => one.license) ||
      shown?.files.some((file) => file.by === "file" && picked.includes(pathOf(file.name)))
  const claim = claimOf(draft)
  const send = async (claimed: typeof claim, done: string) => {
    await declare.mutateAsync({
      declaration: {
        folder: folder.path,
        paths: picked,
        claim: claimed,
        replace: replace && own > 0,
      },
      done,
    })
    setPicked([])
    setReplace(false)
  }

  return (
    <Modal title={t("publishing.declare.title")} close={close}>
      <div className='flex flex-col gap-3'>
        <div className='flex items-center gap-2'>
          <Button
            disabled={!at}
            onClick={() => open(at.includes("/") ? at.slice(0, at.lastIndexOf("/")) : "")}
          >
            <Icon name='up' />
            {t("browse.up")}
          </Button>
          <bdi className='min-w-0 flex-1 text-sm break-all'>{at || folder.path}</bdi>
        </div>
        {isPending && <Loading text={t("browse.loading")} />}
        {error && <Problem>{error.message}</Problem>}
        {shown && (
          <ul
            aria-label={at || folder.path}
            className={twMerge(
              "h-64 overflow-y-auto border border-line-strong",
              isPlaceholderData && "opacity-60",
            )}
          >
            <Row
              name={t("publishing.declare.whole")}
              note={t("publishing.declare.wholeNote")}
              icon='folderOpen'
              checked={whole}
              toggle={() => toggle(at)}
            />
            {shown.folders.map((one) => (
              <Row
                key={one.name}
                name={one.name}
                icon='folder'
                checked={whole || picked.includes(pathOf(one.name))}
                disabled={whole}
                toggle={() => toggle(pathOf(one.name))}
                open={() => open(pathOf(one.name))}
                note={
                  one.pending > 0
                    ? t("publishing.folders.pending", { count: one.pending })
                    : one.license && licenseName(one.license)
                }
                warn={one.pending > 0}
              />
            ))}
            {shown.files.map((file) => (
              <Row
                key={file.name}
                name={file.name}
                icon={fileIcon(file.name)}
                // The file beside it counts more than what is declared here.
                disabled={whole || file.by === "sidecar"}
                checked={(whole && file.by !== "sidecar") || picked.includes(pathOf(file.name))}
                toggle={() => toggle(pathOf(file.name))}
                note={<FileNote file={file} />}
                warn={!file.license}
              />
            ))}
          </ul>
        )}
        {(shown?.more ?? 0) > 0 && (
          <p className='text-sm text-muted'>{t("publishing.declare.more")}</p>
        )}
        {waiting.length > 0 && !whole && (
          <div>
            <Button onClick={() => setPicked(waiting.map((file) => pathOf(file.name)))}>
              {t("publishing.declare.pickWaiting")}
            </Button>
          </div>
        )}
        {picked.length > 0 && (
          <>
            <LicenseFields label={t("publishing.file.license")} draft={draft} change={setDraft} />
            {own > 0 && (
              <label className='flex items-start gap-2'>
                <input
                  type='checkbox'
                  checked={replace}
                  onChange={() => setReplace(!replace)}
                  className='mt-1 size-4 accent-accent'
                />
                {t("publishing.declare.own", { total: own })}
              </label>
            )}
            <div className='flex flex-wrap justify-end gap-2'>
              {declared && (
                <ActionButton action={() => send(undefined, t("publishing.declare.cleared"))}>
                  {t("publishing.declare.clear")}
                </ActionButton>
              )}
              <ActionButton
                look='main'
                disabled={!claim}
                action={() => send(claim, t("publishing.declare.done"))}
              >
                {t("publishing.declare.submit")}
              </ActionButton>
            </div>
          </>
        )}
      </div>
    </Modal>
  )
}

/** The license of a file, and what gives it. */
function FileNote({ file }: { file: FolderFile }) {
  const { t } = useTranslation()
  if (!file.license) return t("publishing.declare.waiting")
  const by = t(`publishing.declare.by.${file.by}`, { folder: file.folder })
  return `${licenseName(file.license)}, ${by}`
}

function Row({
  name,
  note,
  icon,
  checked,
  disabled,
  toggle,
  open,
  warn,
}: {
  name: string
  note?: ReactNode
  icon: IconName
  checked: boolean
  disabled?: boolean
  toggle: () => void
  /** Shows what the folder holds. */
  open?: () => void
  /** Whether something waits for a license. */
  warn?: boolean
}) {
  const label = (
    <>
      <span className={twMerge("shrink-0", icon.startsWith("folder") && "text-accent")}>
        <Icon name={icon} />
      </span>
      <span className='min-w-0'>
        <bdi className='block wrap-anywhere'>{name}</bdi>
        {note && (
          <span className={twMerge("block text-sm text-muted", warn && "text-warn-ink")}>
            {note}
          </span>
        )}
      </span>
    </>
  )
  const inside = "flex min-h-control min-w-0 flex-1 items-center gap-2 py-1 pe-2 text-start"
  return (
    <li className={twMerge("flex items-center gap-2 ps-2 hover:bg-paper", checked && "bg-tint")}>
      <input
        type='checkbox'
        aria-label={name}
        checked={checked}
        disabled={disabled}
        onChange={toggle}
        className='size-4 shrink-0 accent-accent'
      />
      <button
        type='button'
        className={inside}
        disabled={!open && disabled}
        onClick={open ?? toggle}
      >
        {label}
        {open && (
          <span className='ms-auto shrink-0 -rotate-90 text-muted rtl:rotate-90'>
            <Icon name='chevron' size={14} />
          </span>
        )}
      </button>
    </li>
  )
}
