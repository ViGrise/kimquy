import { useState } from "react"
import { useTranslation } from "react-i18next"
import { useNavigate } from "react-router"
import { PathField } from "@/components/PathField"
import { ActionButton, Field, Modal, Note, Select } from "@/components/ui"
import { catalogPath } from "@/config/router"
import { AS_IS } from "@/i18n"
import { CONTACT_EXAMPLE, KINDS } from "@/services/catalogs/catalogs.constant"
import { useCreateCatalog } from "@/services/catalogs/catalogs.hook"
import type { CatalogKind } from "@/services/catalogs/catalogs.type"
import type { Catalog } from "@/services/node/node.type"
import { DEFAULT_LICENSE, LICENSES } from "@/services/publishing/publishing.constant"
import { useAddFolder, usePublishFile } from "@/services/publishing/publishing.hook"
import { catalogName } from "@/utils/catalog"
import { codesIn } from "@/utils/format"

function useLicenseChoices(): [string, string][] {
  const { t } = useTranslation()
  return LICENSES.map((id) => [id, t(`publishing.licenses.${id}`)])
}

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
  const [key, setKey] = useState("")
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
          value={name}
          onChange={(e) => setName(e.target.value)}
        />
        <Field
          label={t("publishing.catalog.contact")}
          type='email'
          placeholder={CONTACT_EXAMPLE}
          value={contact}
          onChange={(e) => setContact(e.target.value)}
          note={t("publishing.catalog.contactNote")}
        />
        <PathField
          label={t("publishing.catalog.key")}
          kind='new'
          name={t("publishing.catalog.keyName", { name: name || "catalog", ...AS_IS })}
          value={key}
          change={setKey}
        />
        <Note tone='warn' title={t("publishing.catalog.keyWarning")}>
          <p className='text-sm'>{t("publishing.catalog.keyNote")}</p>
        </Note>
        <div className='flex justify-end'>
          <ActionButton
            look='main'
            disabled={!name.trim() || !contact.trim() || !key.trim()}
            action={async () => {
              const { id } = await create.mutateAsync({
                catalog: {
                  kind,
                  name: name.trim(),
                  contact: contact.trim(),
                  recoveryOut: key.trim(),
                },
                done: t("publishing.catalog.done"),
              })
              close()
              navigate(catalogPath(id))
            }}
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

export function FileDialog({ catalogs, close }: { catalogs: Catalog[]; close: () => void }) {
  const { t } = useTranslation()
  const publish = usePublishFile()
  const licenses = useLicenseChoices()
  const [catalog, setCatalog] = useState(catalogs[0]?.id ?? "")
  const [file, setFile] = useState("")
  const [title, setTitle] = useState("")
  const [license, setLicense] = useState<string>(DEFAULT_LICENSE)
  const [credit, setCredit] = useState("")
  const [basis, setBasis] = useState("")
  const [where, setWhere] = useState("")
  const free = license === "public-domain"
  const ready = file.trim() && (!free || (basis.trim() && where.trim()))
  return (
    <Modal title={t("publishing.file.title")} close={close}>
      <div className='flex flex-col gap-3'>
        <PathField label={t("publishing.file.file")} kind='file' value={file} change={setFile} />
        {catalogs.length > 1 && (
          <CatalogChoice catalogs={catalogs} value={catalog} change={setCatalog} />
        )}
        <Field
          label={t("publishing.file.name")}
          value={title}
          onChange={(e) => setTitle(e.target.value)}
          note={t("publishing.file.nameNote")}
        />
        <Select
          label={t("publishing.file.license")}
          value={license}
          options={licenses}
          change={setLicense}
        />
        {free ? (
          <>
            <Field
              label={t("publishing.file.basis")}
              placeholder={t("publishing.file.basisPlaceholder")}
              value={basis}
              onChange={(e) => setBasis(e.target.value)}
            />
            <Field
              label={t("publishing.file.where")}
              placeholder={t("publishing.file.wherePlaceholder")}
              value={where}
              onChange={(e) => setWhere(e.target.value)}
            />
          </>
        ) : (
          <Field
            label={t("publishing.file.credit")}
            value={credit}
            onChange={(e) => setCredit(e.target.value)}
            note={t("publishing.file.creditNote")}
          />
        )}
        {license === "LicenseRef-own-work" && (
          <p className='text-sm text-warn-ink'>{t("publishing.file.ownWork")}</p>
        )}
        <div className='flex items-center justify-between gap-4'>
          <p className='text-sm text-muted'>{t("publishing.file.mayShare")}</p>
          <ActionButton
            look='main'
            disabled={!ready}
            action={async () => {
              await publish.mutateAsync({
                file: {
                  catalog,
                  file: file.trim(),
                  title: title.trim() || undefined,
                  license,
                  basis: free ? basis.trim() : undefined,
                  jurisdictions: free
                    ? codesIn(where).map((code) => code.toUpperCase())
                    : undefined,
                  attribution: credit.trim() || undefined,
                },
                done: t("publishing.file.done"),
              })
              close()
            }}
          >
            {t("publishing.file.submit")}
          </ActionButton>
        </div>
      </div>
    </Modal>
  )
}

export function FolderDialog({ catalogs, close }: { catalogs: Catalog[]; close: () => void }) {
  const { t } = useTranslation()
  const add = useAddFolder()
  const licenses = useLicenseChoices()
  const [catalog, setCatalog] = useState(catalogs[0]?.id ?? "")
  const [path, setPath] = useState("")
  const [license, setLicense] = useState("")
  return (
    <Modal title={t("publishing.folder.title")} close={close}>
      <div className='flex flex-col gap-3'>
        <PathField
          label={t("publishing.folder.folder")}
          kind='folder'
          value={path}
          change={setPath}
        />
        {catalogs.length > 1 && (
          <CatalogChoice catalogs={catalogs} value={catalog} change={setCatalog} />
        )}
        <Select
          label={t("publishing.folder.license")}
          value={license}
          options={[
            ["", t("publishing.folder.noLicense")],
            // A public-domain claim needs its reasons for each file.
            ...licenses.filter(([id]) => id !== "public-domain"),
          ]}
          change={setLicense}
        />
        <p className='text-sm text-muted'>
          {license ? t("publishing.folder.everyFile") : t("publishing.folder.waits")}
        </p>
        <div className='flex justify-end'>
          <ActionButton
            look='main'
            disabled={!path.trim()}
            action={async () => {
              await add.mutateAsync({
                folder: { path: path.trim(), catalog, license: license || undefined },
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
