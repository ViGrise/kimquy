import { useId, useRef, useState } from "react"
import { useTranslation } from "react-i18next"
import { Button, Label, Modal, Note, Problem } from "@/components/ui"
import { type MadeFile, useKeyFiles } from "@/hooks/useKeyFiles"
import type { GivenFile } from "@/services/catalogs/catalogs.type"
import { type GivenKind, readGiven } from "@/utils/files"
import { PathField } from "./PathField"

/** Whether a file was given. */
export const isGiven = (file: GivenFile | undefined): file is GivenFile =>
  typeof file === "string" ? file.trim() !== "" : file !== undefined

/** A file the person must hand to the node: from this computer, or by its path on the node's machine. */
export function GivenFileField({
  label,
  kind = "key",
  value,
  change,
}: {
  label: string
  kind?: GivenKind
  value: GivenFile | undefined
  change: (file: GivenFile | undefined) => void
}) {
  const { t } = useTranslation()
  const { way } = useKeyFiles()
  const id = useId()
  const input = useRef<HTMLInputElement>(null)
  const [error, setError] = useState<string>()
  if (way !== "transfer") {
    return (
      <PathField
        label={label}
        required
        kind='file'
        value={typeof value === "string" ? value : ""}
        change={change}
      />
    )
  }
  return (
    <div className='flex flex-col gap-1'>
      <Label htmlFor={id} required>
        {label}
      </Label>
      <div className='flex items-center gap-2'>
        <input
          ref={input}
          id={id}
          type='file'
          aria-required
          className='sr-only'
          onChange={async (event) => {
            const file = event.target.files?.[0]
            if (!file) return
            // The same file may be chosen again after it changed.
            event.target.value = ""
            const data = await readGiven(file, kind)
            change(data && { name: file.name, data })
            setError(data ? undefined : t(`keys.wrong.${kind}`, { name: file.name }))
          }}
        />
        <Button onClick={() => input.current?.click()}>{t("browse.file")}</Button>
        {typeof value === "object" && <bdi className='min-w-0 truncate text-sm'>{value.name}</bdi>}
      </div>
      {error && <Problem>{error}</Problem>}
    </div>
  )
}

/** Tells how the person gets a new key, and asks for a path where it goes to the node's machine. */
export function NewKeyField({
  label,
  name,
  value,
  change,
}: {
  label: string
  /** The name of the file unless the person writes another. */
  name: string
  value: string
  change: (path: string) => void
}) {
  const { t } = useTranslation()
  const { way } = useKeyFiles()
  if (way !== "path") return <p className='text-sm text-muted'>{t("keys.made.soon")}</p>
  return (
    <>
      <PathField label={label} required kind='new' name={name} value={value} change={change} />
      <p className='text-sm text-muted'>{t("keys.made.openWay")}</p>
    </>
  )
}

/** Files that were just saved on this computer, which the node does not have. */
export function MadeFiles({ files }: { files: MadeFile[] }) {
  const { t } = useTranslation()
  const { save } = useKeyFiles()
  return (
    <>
      <Note tone='warn' title={t("keys.made.title")}>
        <p className='text-sm'>{t("keys.made.text")}</p>
      </Note>
      {files.map((file) => (
        <div key={file.name} className='flex flex-wrap items-center justify-between gap-2'>
          <bdi className='min-w-0 text-sm break-all'>{file.name}</bdi>
          <Button onClick={() => save([file])}>{t("keys.made.again")}</Button>
        </div>
      ))}
    </>
  )
}

/** [`MadeFiles`] in a dialog, the last step of what made them. */
export function MadeFilesDialog({
  title,
  files,
  close,
}: {
  title: string
  files: MadeFile[]
  close: () => void
}) {
  const { t } = useTranslation()
  return (
    <Modal title={title} close={close}>
      <div className='flex flex-col gap-3'>
        <MadeFiles files={files} />
        <div className='flex justify-end'>
          <Button look='main' onClick={close}>
            {t("common.close")}
          </Button>
        </div>
      </div>
    </Modal>
  )
}
