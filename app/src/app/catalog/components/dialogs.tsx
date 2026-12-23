import { type ReactNode, useEffect, useState } from "react"
import { useTranslation } from "react-i18next"
import {
  GivenFileField,
  MadeFiles,
  MadeFilesDialog,
  NewKeyField,
  isGiven,
} from "@/components/KeyFiles"
import { PathField } from "@/components/PathField"
import {
  ActionButton,
  Button,
  Field,
  Loading,
  type Look,
  Modal,
  Problem,
  Select,
  Toggle,
} from "@/components/ui"
import { useCopy } from "@/hooks/useCopy"
import { type MadeFile, useKeyFiles } from "@/hooks/useKeyFiles"
import { AS_IS } from "@/i18n"
import { CONTACT_EXAMPLE, REASONS } from "@/services/catalogs/catalogs.constant"
import { useRequestOwner, useSign, useSignerKey } from "@/services/catalogs/catalogs.hook"
import type {
  Details,
  GivenFile,
  Reason,
  Signer,
  StoredFile,
} from "@/services/catalogs/catalogs.type"
import { codesIn, fileName } from "@/utils/format"
import { readId } from "@/utils/id"

/** A dialog that asks for something and signs a change with it. It stays open when the action answers `false`. */
export function SignDialog({
  title,
  close,
  submit,
  action,
  disabled,
  look = "main",
  children,
}: {
  title: string
  close: () => void
  submit: string
  action: () => Promise<unknown>
  disabled?: boolean
  look?: Look
  children: ReactNode
}) {
  const { t } = useTranslation()
  return (
    <Modal title={title} close={close}>
      <div className='flex flex-col gap-3'>
        {children}
        <div className='flex justify-end gap-2'>
          <Button onClick={close}>{t("common.cancel")}</Button>
          <ActionButton
            look={look}
            disabled={disabled}
            action={async () => {
              if ((await action()) !== false) close()
            }}
          >
            {submit}
          </ActionButton>
        </div>
      </div>
    </Modal>
  )
}

export function EditDialog({
  catalog,
  details,
  close,
}: {
  catalog: string
  details: Details
  close: () => void
}) {
  const { t } = useTranslation()
  const sign = useSign()
  const [name, setName] = useState(details.name)
  const [contact, setContact] = useState(details.contact)
  const [description, setDescription] = useState(details.description ?? "")
  const [homepage, setHomepage] = useState(details.homepage ?? "")
  const [languages, setLanguages] = useState(details.languages.join(", "))
  return (
    <SignDialog
      title={t("catalog.edit.title")}
      close={close}
      submit={t("common.save")}
      disabled={!name.trim() || !contact.trim()}
      action={() =>
        sign(
          "editCatalog",
          {
            catalog,
            name: name.trim(),
            contact: contact.trim(),
            description: description.trim(),
            homepage: homepage.trim(),
            languages: codesIn(languages),
          },
          t("catalog.edit.done"),
        )
      }
    >
      <Field
        label={t("publishing.catalog.name")}
        required
        value={name}
        onChange={(e) => setName(e.target.value)}
      />
      <Field
        label={t("catalog.about.contact")}
        required
        placeholder={CONTACT_EXAMPLE}
        value={contact}
        onChange={(e) => setContact(e.target.value)}
        note={t("publishing.catalog.contactNote")}
      />
      <Field
        label={t("catalog.about.description")}
        value={description}
        onChange={(e) => setDescription(e.target.value)}
      />
      <Field
        label={t("catalog.about.homepage")}
        value={homepage}
        onChange={(e) => setHomepage(e.target.value)}
      />
      <Field
        label={t("catalog.about.languages")}
        value={languages}
        onChange={(e) => setLanguages(e.target.value)}
        note={t("catalog.edit.languagesNote")}
      />
    </SignDialog>
  )
}

export function AddSignerDialog({ catalog, close }: { catalog: string; close: () => void }) {
  const { t } = useTranslation()
  const sign = useSign()
  const [typed, setTyped] = useState("")
  const [label, setLabel] = useState("")
  const key = readId(typed)
  return (
    <SignDialog
      title={t("catalog.addSigner.title")}
      close={close}
      submit={t("catalog.addSigner.submit")}
      disabled={!key || !label.trim()}
      action={() =>
        sign(
          "addSigner",
          { catalog, key: key ?? "", label: label.trim() },
          t("catalog.addSigner.done"),
        )
      }
    >
      <p>{t("catalog.addSigner.text")}</p>
      <Field
        label={t("catalog.addSigner.key")}
        required
        value={typed}
        onChange={(e) => setTyped(e.target.value)}
        note={typed.trim() && !key ? t("common.follow.idInvalid") : undefined}
      />
      <Field
        label={t("catalog.addSigner.label")}
        required
        placeholder={t("catalog.addSigner.labelPlaceholder")}
        value={label}
        onChange={(e) => setLabel(e.target.value)}
      />
    </SignDialog>
  )
}

export function RevokeDialog({
  catalog,
  signer,
  close,
}: {
  catalog: string
  signer: Signer
  close: () => void
}) {
  const { t } = useTranslation()
  const sign = useSign()
  const [discard, setDiscard] = useState(false)
  return (
    <SignDialog
      title={t("catalog.revoke.title", { name: signer.label })}
      close={close}
      look='danger'
      submit={t("catalog.revoke.submit")}
      action={() =>
        sign("revokeSigner", { catalog, key: signer.key, discard }, t("catalog.revoke.done"))
      }
    >
      <p>{t("catalog.revoke.text")}</p>
      <Toggle
        label={t("catalog.revoke.discard")}
        note={t("catalog.revoke.discardNote")}
        on={discard}
        change={setDiscard}
      />
    </SignDialog>
  )
}

/** Shows the key of this node for the owner to add. */
export function AskDialog({ catalog, close }: { catalog: string; close: () => void }) {
  const { t } = useTranslation()
  const copy = useCopy()
  const { mutate, data, error } = useSignerKey(catalog)
  useEffect(() => mutate(), [mutate])
  return (
    <Modal title={t("catalog.askToPublish.title")} close={close}>
      <div className='flex flex-col gap-3'>
        <p>{t("catalog.askToPublish.text")}</p>
        {error && <Problem>{error.message}</Problem>}
        {!data && !error && <Loading text={t("catalog.about.loading")} />}
        {data && (
          <>
            <code className='bg-paper p-2.5 break-all'>{data.key}</code>
            <div className='flex justify-end'>
              <Button look='main' onClick={() => copy(data.key, t("catalog.askToPublish.copied"))}>
                {t("catalog.askToPublish.copy")}
              </Button>
            </div>
          </>
        )}
      </div>
    </Modal>
  )
}

/** Makes a request to own a catalog and shows the key its owner compares. */
export function RequestOwnerDialog({
  catalog,
  name,
  close,
}: {
  catalog: string
  name: string
  close: () => void
}) {
  const { t } = useTranslation()
  const copy = useCopy()
  const ask = useRequestOwner(catalog)
  const { way, place, save } = useKeyFiles()
  const [out, setOut] = useState("")
  const [next, setNext] = useState("")
  const [files, setFiles] = useState<MadeFile[]>([])
  const outName = t("catalog.requestOwner.outName", { name, ...AS_IS })
  const nextName = t("catalog.recover.nextName", { name, ...AS_IS })
  const submit = async () => {
    const requestOut = await place(outName, out)
    if (requestOut === null) return
    const recoveryOut = await place(nextName, next)
    if (recoveryOut === null) return
    const { request, recoveryKey } = await ask.mutateAsync({ out: requestOut, recoveryOut })
    if (!recoveryKey) return
    const made = [
      { name: outName, data: request },
      { name: nextName, data: recoveryKey },
    ]
    setFiles(made)
    await save(made)
  }
  return (
    <Modal title={t("catalog.requestOwner.title")} close={close}>
      <div className='flex flex-col gap-3'>
        <p>{t("catalog.requestOwner.text")}</p>
        {ask.data ? (
          <>
            {files.length > 0 && <MadeFiles files={files} />}
            <p>{t("catalog.requestOwner.tell")}</p>
            <code className='bg-paper p-2.5 break-all'>{ask.data.key}</code>
            <div className='flex justify-end'>
              <Button
                look='main'
                onClick={() => copy(ask.data.key, t("catalog.askToPublish.copied"))}
              >
                {t("catalog.askToPublish.copy")}
              </Button>
            </div>
          </>
        ) : (
          <>
            {way === "path" && (
              <PathField
                label={t("catalog.requestOwner.out")}
                required
                kind='new'
                name={outName}
                value={out}
                change={setOut}
              />
            )}
            <NextRecovery name={nextName} value={next} change={setNext} />
            <div className='flex justify-end gap-2'>
              <Button onClick={close}>{t("common.cancel")}</Button>
              <ActionButton
                look='main'
                disabled={way === "path" && (!out.trim() || !next.trim())}
                action={submit}
              >
                {t("catalog.requestOwner.submit")}
              </ActionButton>
            </div>
          </>
        )}
      </div>
    </Modal>
  )
}

/** Hands a catalog to the node that asked to own it. */
export function TransferDialog({ catalog, close }: { catalog: string; close: () => void }) {
  const { t } = useTranslation()
  const sign = useSign()
  const [request, setRequest] = useState<GivenFile>()
  const [typed, setTyped] = useState("")
  const [recovery, setRecovery] = useState<GivenFile>()
  const key = readId(typed)
  return (
    <SignDialog
      title={t("catalog.transfer.title")}
      close={close}
      look='danger'
      submit={t("catalog.transfer.submit")}
      disabled={!isGiven(request) || !key || !isGiven(recovery)}
      action={async () => {
        if (!isGiven(request) || !key || !isGiven(recovery)) return false
        await sign("transferOwner", { catalog, request, key, recovery }, t("catalog.transfer.done"))
      }}
    >
      <p>{t("catalog.transfer.text")}</p>
      <GivenFileField
        kind='request'
        label={t("catalog.transfer.request")}
        value={request}
        change={setRequest}
      />
      <Field
        label={t("catalog.transfer.key")}
        required
        value={typed}
        onChange={(e) => setTyped(e.target.value)}
        note={typed.trim() && !key ? t("common.follow.idInvalid") : t("catalog.transfer.keyNote")}
      />
      <GivenFileField label={t("catalog.recover.key")} value={recovery} change={setRecovery} />
      <p className='text-sm text-warn-ink'>{t("catalog.transfer.recovery")}</p>
    </SignDialog>
  )
}

/** Where the recovery key goes that counts from the next owner key on. */
function NextRecovery(props: { name: string; value: string; change: (path: string) => void }) {
  const { t } = useTranslation()
  return (
    <>
      <NewKeyField label={t("catalog.recover.next")} {...props} />
      <p className='text-sm text-muted'>{t("catalog.recover.nextNote")}</p>
    </>
  )
}

/** Gives a catalog a new owner key on this node, which may be the owner already. */
export function RecoverDialog({
  catalog,
  name,
  owned,
  close,
}: {
  catalog: string
  name: string
  owned: boolean
  close: () => void
}) {
  const { t } = useTranslation()
  const sign = useSign()
  const { way, place, save } = useKeyFiles()
  const [recovery, setRecovery] = useState<GivenFile>()
  const [next, setNext] = useState("")
  const [files, setFiles] = useState<MadeFile[]>()
  const nextName = t("catalog.recover.nextName", { name, ...AS_IS })
  const title = t(owned ? "catalog.rotate.title" : "catalog.recover.title")
  if (files) return <MadeFilesDialog title={title} files={files} close={close} />
  return (
    <SignDialog
      title={title}
      close={close}
      submit={t(owned ? "catalog.rotate.submit" : "catalog.recover.submit")}
      disabled={!isGiven(recovery) || (way === "path" && !next.trim())}
      action={async () => {
        const recoveryOut = await place(nextName, next)
        if (recoveryOut === null || !isGiven(recovery)) return false
        const { recoveryKey } = await sign(
          "recoverCatalog",
          { catalog, recovery, recoveryOut },
          t("catalog.recover.done"),
        )
        if (!recoveryKey) return true
        const made = [{ name: nextName, data: recoveryKey }]
        setFiles(made)
        await save(made)
        return false
      }}
    >
      <p>{t(owned ? "catalog.rotate.text" : "catalog.recover.text")}</p>
      <GivenFileField label={t("catalog.recover.key")} value={recovery} change={setRecovery} />
      <NextRecovery name={nextName} value={next} change={setNext} />
      {!owned && <p className='text-sm text-warn-ink'>{t("catalog.recover.stolen")}</p>}
    </SignDialog>
  )
}

export function ReasonChoice({
  value,
  change,
}: {
  value: Reason
  change: (reason: Reason) => void
}) {
  const { t } = useTranslation()
  return (
    <Select
      label={t("catalog.remove.reason")}
      value={value}
      options={REASONS.map((id) => [id, t(`catalog.reasons.${id}`)])}
      change={(id) => change(id as Reason)}
    />
  )
}

export function RemoveFileDialog({
  catalog,
  file,
  close,
}: {
  catalog: string
  file: StoredFile
  close: () => void
}) {
  const { t } = useTranslation()
  const sign = useSign()
  const [reason, setReason] = useState<Reason>("error")
  return (
    <SignDialog
      title={t("catalog.remove.title", { name: fileName(file.path) })}
      close={close}
      look='danger'
      submit={t("catalog.remove.submit")}
      action={() =>
        sign("unpublishFile", { catalog, content: file.content, reason }, t("catalog.remove.done"))
      }
    >
      <p>{t("catalog.remove.text")}</p>
      <ReasonChoice value={reason} change={setReason} />
    </SignDialog>
  )
}
