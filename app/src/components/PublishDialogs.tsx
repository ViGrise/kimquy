import { useState } from "react"
import { useTranslation } from "react-i18next"
import { useNavigate } from "react-router"
import { CatalogFolderField } from "@/components/CatalogFolderField"
import { ChooseFiles } from "@/components/ChooseFiles"
import { GivenFileField, MadeFilesDialog, NewKeyField, isGiven } from "@/components/KeyFiles"
import { LicenseFields, claimOf, useLicenseDraft } from "@/components/LicenseFields"
import { PathField } from "@/components/PathField"
import { ActionButton, Button, Field, Modal, Note, Segmented, Select } from "@/components/ui"
import { catalogPath } from "@/config/router"
import { type MadeFile, useKeyFiles } from "@/hooks/useKeyFiles"
import { useUpload } from "@/hooks/useUpload"
import { AS_IS } from "@/i18n"
import { useClient } from "@/providers/ClientProvider"
import { CONTACT_EXAMPLE, KINDS } from "@/services/catalogs/catalogs.constant"
import { useCreateCatalog } from "@/services/catalogs/catalogs.hook"
import type { CatalogKind, GivenFile } from "@/services/catalogs/catalogs.type"
import type { Catalog } from "@/services/node/node.type"
import { DEFAULT_LICENSE } from "@/services/publishing/publishing.constant"
import { useAddFolder, usePlaceFolder, usePublishFile } from "@/services/publishing/publishing.hook"
import type { Folder } from "@/services/publishing/publishing.type"
import type { Chosen, FolderDestination } from "@/services/uploads/uploads.type"
import { catalogName } from "@/utils/catalog"
import { fullPath, lastName } from "@/utils/paths"

/** Creates a catalog, then opens its page. */
export function CatalogDialog({
  first = false,
  close,
}: {
  /** Whether the person came to publish and has no catalog yet. */
  first?: boolean
  close: () => void
}) {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const create = useCreateCatalog()
  const [kind, setKind] = useState<CatalogKind>("content")
  const [name, setName] = useState("")
  const [contact, setContact] = useState("")
  const [source, setSource] = useState<"new" | "kept">("new")
  const [kept, setKept] = useState<GivenFile>()
  const [path, setPath] = useState("")
  const [made, setMade] = useState<{ id: string; files: MadeFile[] }>()
  const { way, place, save } = useKeyFiles()
  const keyName = t("publishing.catalog.keyName", { name: name.trim() || "catalog", ...AS_IS })
  const hasKey = source === "kept" ? isGiven(kept) : way !== "path" || !!path.trim()

  const show = (id: string) => {
    close()
    navigate(catalogPath(id))
  }
  const submit = async () => {
    const recoveryOut = source === "new" ? await place(keyName, path) : undefined
    if (recoveryOut === null) return
    const { id, recoveryKey } = await create.mutateAsync({
      catalog: {
        kind,
        name: name.trim(),
        contact: contact.trim(),
        recoveryOut,
        recovery: source === "kept" ? kept : undefined,
      },
      done: t(source === "kept" ? "publishing.catalog.doneKept" : "publishing.catalog.done"),
    })
    if (!recoveryKey) return show(id)
    const files = [{ name: keyName, data: recoveryKey }]
    // The key is nowhere else, so the dialog keeps it until the person goes on.
    setMade({ id, files })
    await save(files)
  }

  if (made) {
    return (
      <MadeFilesDialog
        title={t("publishing.catalog.title")}
        files={made.files}
        close={() => show(made.id)}
      />
    )
  }
  return (
    <Modal title={t("publishing.catalog.title")} close={close}>
      <div className='flex flex-col gap-3'>
        {first && <p className='text-muted'>{t("publishing.first.text")}</p>}
        <Select
          label={t("publishing.catalog.kind")}
          value={kind}
          options={KINDS.map((id) => [id, t(`publishing.kinds.${id}`)])}
          change={(id) => setKind(id as CatalogKind)}
        />
        <Field
          label={t("publishing.catalog.name")}
          required
          value={name}
          onChange={(e) => setName(e.target.value)}
        />
        <Field
          label={t("publishing.catalog.contact")}
          required
          type='email'
          placeholder={CONTACT_EXAMPLE}
          value={contact}
          onChange={(e) => setContact(e.target.value)}
          note={t("publishing.catalog.contactNote")}
        />
        <div className='flex flex-col items-start gap-1'>
          <span className='text-sm font-semibold'>{t("catalog.recover.key")}</span>
          <Segmented
            label={t("catalog.recover.key")}
            value={source}
            options={[
              ["new", t("publishing.catalog.newKey")],
              ["kept", t("publishing.catalog.keptKey")],
            ]}
            change={setSource}
          />
        </div>
        {source === "kept" ? (
          <>
            <GivenFileField
              label={t("publishing.catalog.keptFile")}
              value={kept}
              change={setKept}
            />
            <Note tone='warn' title={t("publishing.catalog.keptWarning")}>
              <p className='text-sm'>{t("publishing.catalog.keptNote")}</p>
            </Note>
          </>
        ) : (
          <>
            <NewKeyField
              label={t("publishing.catalog.key")}
              name={keyName}
              value={path}
              change={setPath}
            />
            <Note tone='warn' title={t("publishing.catalog.keyWarning")}>
              <p className='text-sm'>{t("publishing.catalog.keyNote")}</p>
            </Note>
          </>
        )}
        <div className='flex justify-end'>
          <ActionButton
            look='main'
            disabled={!name.trim() || !contact.trim() || !hasKey}
            action={submit}
          >
            {t("publishing.catalog.submit")}
          </ActionButton>
        </div>
      </div>
    </Modal>
  )
}

const CatalogChoice = (props: {
  catalogs: Catalog[]
  value: string
  change: (id: string) => void
}) => {
  const { t } = useTranslation()
  return (
    <Select
      label={t("explore.column.catalog")}
      value={props.value}
      options={props.catalogs.map((c) => [c.id, catalogName(c, c.id)])}
      change={props.change}
    />
  )
}

/** Publishes files in one of `catalogs`, in `folder` of it unless another is typed. */
export function FileDialog({
  catalogs,
  folder: first = "",
  files: dropped = [],
  close,
}: {
  catalogs: Catalog[]
  folder?: string
  /** Files that are chosen already. */
  files?: Chosen[]
  close: () => void
}) {
  const { t } = useTranslation()
  const { desktop } = useClient()
  const publish = usePublishFile()
  const upload = useUpload()
  const [catalog, setCatalog] = useState(catalogs[0]?.id ?? "")
  const chosen = catalogs.find((one) => one.id === catalog)
  const [from, setFrom] = useState<"here" | "node">("here")
  const [files, setFiles] = useState(dropped)
  const [again, setAgain] = useState(false)
  const [file, setFile] = useState("")
  const [folder, setFolder] = useState(first)
  const [title, setTitle] = useState("")
  const [draft, setDraft] = useLicenseDraft(DEFAULT_LICENSE)
  const claim = claimOf(draft)
  const given = from === "here" ? files.length > 0 : !!file.trim()
  const submit = async () => {
    if (!claim || !chosen) return
    const into = folder.trim()
    const named = title.trim() || undefined
    if (from === "here") {
      upload({
        to: { catalog: { id: catalog, folder: into } },
        label: catalogName(chosen, catalog),
        claim,
        title: named,
        replace: again,
        files,
      })
    } else {
      await publish.mutateAsync({
        file: { ...claim, catalog, file: file.trim(), folder: into || undefined, title: named },
        done: t("publishing.file.done"),
      })
    }
    close()
  }
  return (
    <Modal title={t("publishing.file.title")} close={close}>
      <div className='flex flex-col gap-3'>
        {!desktop && (
          <Segmented
            label={t("upload.from")}
            value={from}
            options={[
              ["here", t("upload.here")],
              ["node", t("upload.node")],
            ]}
            change={setFrom}
          />
        )}
        {from === "here" ? (
          <ChooseFiles chosen={files} change={setFiles} />
        ) : (
          <PathField
            label={t("publishing.file.file")}
            required
            kind='file'
            value={file}
            change={setFile}
          />
        )}
        {catalogs.length > 1 && (
          <CatalogChoice catalogs={catalogs} value={catalog} change={setCatalog} />
        )}
        {chosen && <CatalogFolderField catalog={chosen} value={folder} change={setFolder} />}
        {(from === "node" || files.length < 2) && (
          <Field
            label={t("publishing.file.name")}
            value={title}
            onChange={(e) => setTitle(e.target.value)}
            note={t("publishing.file.nameNote")}
          />
        )}
        <LicenseFields label={t("publishing.file.license")} draft={draft} change={setDraft} />
        {from === "here" && (
          <>
            <label className='flex items-start gap-2 text-sm'>
              <input
                type='checkbox'
                checked={again}
                onChange={() => setAgain(!again)}
                className='mt-0.5 size-4 shrink-0 accent-accent'
              />
              {t("upload.again")}
            </label>
            <p className='text-sm text-muted'>{t("upload.copyNote")}</p>
          </>
        )}
        <div className='flex items-center justify-between gap-4'>
          <p className='text-sm text-muted'>{t("publishing.file.mayShare")}</p>
          <ActionButton look='main' disabled={!given || !claim} action={submit}>
            {t("publishing.file.submit")}
          </ActionButton>
        </div>
      </div>
    </Modal>
  )
}

/** Sends files of this computer into a folder on the node's machine. */
export function AddFilesDialog({
  to,
  files: dropped = [],
  close,
}: {
  to: FolderDestination
  /** Files that are chosen already. */
  files?: Chosen[]
  close: () => void
}) {
  const { t } = useTranslation()
  const upload = useUpload()
  const [files, setFiles] = useState(dropped)
  const [draft, setDraft] = useLicenseDraft("")
  const publishes = "publishFolder" in to
  const { path, folder } = publishes ? to.publishFolder : to.folder
  const claim = publishes ? claimOf(draft) : undefined
  return (
    <Modal title={t("upload.addFiles")} close={close}>
      <div className='flex flex-col gap-3'>
        <p className='text-sm text-muted'>
          {t("upload.addNote")} <bdi className='break-all text-ink'>{fullPath(path, folder)}</bdi>
        </p>
        <ChooseFiles chosen={files} change={setFiles} />
        {publishes && (
          <LicenseFields
            label={t("publishing.file.license")}
            none={t("upload.folderLicense")}
            draft={draft}
            change={setDraft}
          />
        )}
        <div className='flex items-center justify-between gap-4'>
          <p className='text-sm text-muted'>{publishes && t("publishing.file.mayShare")}</p>
          <Button
            look='main'
            disabled={files.length === 0 || (publishes && !!draft.license && !claim)}
            onClick={() => {
              upload({ to, label: lastName(folder || path), claim, files })
              close()
            }}
          >
            {t("upload.add")}
          </Button>
        </div>
      </div>
    </Modal>
  )
}

export function FolderDialog({ catalogs, close }: { catalogs: Catalog[]; close: () => void }) {
  const { t } = useTranslation()
  const add = useAddFolder()
  const [catalog, setCatalog] = useState(catalogs[0]?.id ?? "")
  const chosen = catalogs.find((one) => one.id === catalog)
  const [path, setPath] = useState("")
  const [into, setInto] = useState("")
  const [draft, setDraft] = useLicenseDraft("")
  const claim = claimOf(draft)
  return (
    <Modal title={t("publishing.folder.title")} close={close}>
      <div className='flex flex-col gap-3'>
        <PathField
          label={t("publishing.folder.folder")}
          required
          kind='folder'
          value={path}
          change={setPath}
        />
        {catalogs.length > 1 && (
          <CatalogChoice catalogs={catalogs} value={catalog} change={setCatalog} />
        )}
        {chosen && <CatalogFolderField catalog={chosen} value={into} change={setInto} />}
        <LicenseFields
          label={t("publishing.folder.license")}
          none={t("publishing.folder.noLicense")}
          draft={draft}
          change={setDraft}
        />
        <p className='text-sm text-muted'>
          {draft.license ? t("publishing.folder.everyFile") : t("publishing.folder.waits")}
        </p>
        <div className='flex justify-end'>
          <ActionButton
            look='main'
            disabled={!path.trim() || (!!draft.license && !claim)}
            action={async () => {
              await add.mutateAsync({
                folder: { path: path.trim(), catalog, claim, into: into.trim() },
                done: t("publishing.folder.done"),
              })
              close()
            }}
          >
            {t("publishing.folder.submit")}
          </ActionButton>
        </div>
      </div>
    </Modal>
  )
}

/** Changes the folder of the catalog that the files of a publish folder go to. */
export function PlaceFolderDialog({
  catalog,
  folder,
  close,
}: {
  catalog: Catalog
  folder: Folder
  close: () => void
}) {
  const { t } = useTranslation()
  const place = usePlaceFolder()
  const [into, setInto] = useState(folder.into)
  return (
    <Modal title={t("publishing.file.folder")} close={close}>
      <div className='flex flex-col gap-3'>
        <p className='text-sm text-muted'>{t("publishing.folders.placeNote")}</p>
        <CatalogFolderField catalog={catalog} value={into} change={setInto} />
        <div className='flex justify-end gap-2'>
          <Button onClick={close}>{t("common.cancel")}</Button>
          <ActionButton
            look='main'
            disabled={into.trim() === folder.into}
            action={async () => {
              const done = t("publishing.folders.placed")
              await place.mutateAsync({ path: folder.path, into: into.trim(), done })
              close()
            }}
          >
            {t("common.save")}
          </ActionButton>
        </div>
      </div>
    </Modal>
  )
}
