import { useState } from "react"
import { useTranslation } from "react-i18next"
import { CatalogLabel } from "@/components/CatalogLabel"
import { ActionButton, Button, Field, Loading, Panel, PanelTitle, Problem } from "@/components/ui"
import { useEntries, useSign } from "@/services/catalogs/catalogs.hook"
import type { Reason } from "@/services/catalogs/catalogs.type"
import type { Catalog } from "@/services/node/node.type"
import { readId } from "@/utils/id"
import { ReasonChoice, SignDialog } from "./dialogs"

type Kind = "directory" | "blocklist"

/** The catalogs a directory lists or the files a blocklist blocks, which its publisher changes here. */
export function Entries({ catalog, kind }: { catalog: Catalog; kind: Kind }) {
  const { t } = useTranslation()
  const listed = useEntries(catalog.id)
  const sign = useSign()
  const [adding, setAdding] = useState(false)
  const remove = (id: string) => {
    const done = t(`catalog.entries.${kind}.removed`)
    return kind === "directory"
      ? sign("unlistCatalog", { directory: catalog.id, catalog: id }, done)
      : sign("unblock", { blocklist: catalog.id, content: id }, done)
  }
  return (
    <Panel>
      <div className='flex flex-wrap items-start justify-between gap-3'>
        <PanelTitle>{t(`catalog.entries.${kind}.title`)}</PanelTitle>
        {catalog.published && (
          <Button look='main' onClick={() => setAdding(true)}>
            {t(`catalog.entries.${kind}.add`)}
          </Button>
        )}
      </div>
      {listed.error && <Problem>{listed.error.message}</Problem>}
      {listed.isPending && <Loading text={t("catalog.entries.loading")} />}
      {listed.data?.total === 0 && (
        <p className='text-muted'>{t(`catalog.entries.${kind}.none`)}</p>
      )}
      <ul>
        {listed.data?.entries.map((entry) => (
          <li
            key={entry.id}
            className='flex flex-wrap items-center justify-between gap-3 border-b border-line-soft py-1.5 last:border-0'
          >
            <div className='min-w-0'>
              <p className='font-semibold wrap-anywhere'>
                {kind === "directory" ? (
                  <CatalogLabel>{entry.name}</CatalogLabel>
                ) : (
                  t(`catalog.reasons.${entry.name}`)
                )}
              </p>
              {entry.about && <p className='wrap-anywhere'>{entry.about}</p>}
              <code className='text-sm break-all text-muted'>{entry.id}</code>
            </div>
            {catalog.published && (
              <ActionButton action={() => remove(entry.id)}>
                {t(`catalog.entries.${kind}.remove`)}
              </ActionButton>
            )}
          </li>
        ))}
      </ul>
      {listed.data && listed.data.total > listed.data.entries.length && (
        <p className='mt-2 text-sm text-muted'>
          {t("catalog.entries.more", {
            shown: listed.data.entries.length,
            total: listed.data.total,
          })}
        </p>
      )}
      {adding && <AddDialog catalog={catalog.id} kind={kind} close={() => setAdding(false)} />}
    </Panel>
  )
}

function AddDialog({ catalog, kind, close }: { catalog: string; kind: Kind; close: () => void }) {
  const { t } = useTranslation()
  const sign = useSign()
  const [typed, setTyped] = useState("")
  const [name, setName] = useState("")
  const [about, setAbout] = useState("")
  const [reason, setReason] = useState<Reason>("copyright")
  const id = readId(typed)
  const add = async () => {
    if (!id) return
    const done = t(`catalog.entries.${kind}.done`)
    const text = about.trim() || undefined
    if (kind === "directory") {
      const listing = { directory: catalog, catalog: id, name: name.trim() || undefined }
      await sign("listCatalog", { ...listing, description: text }, done)
    } else {
      await sign("block", { blocklist: catalog, content: id, reason, note: text }, done)
    }
  }
  return (
    <SignDialog
      title={t(`catalog.entries.${kind}.add`)}
      close={close}
      submit={t(`catalog.entries.${kind}.submit`)}
      disabled={!id}
      action={add}
    >
      <Field
        label={t(`catalog.entries.${kind}.id`)}
        required
        value={typed}
        onChange={(e) => setTyped(e.target.value)}
        note={typed.trim() && !id ? t("common.follow.idInvalid") : undefined}
      />
      {kind === "directory" ? (
        <Field
          label={t("catalog.entries.directory.name")}
          value={name}
          onChange={(e) => setName(e.target.value)}
          note={t("catalog.entries.directory.nameNote")}
        />
      ) : (
        <ReasonChoice value={reason} change={setReason} />
      )}
      <Field
        label={t(`catalog.entries.${kind}.about`)}
        value={about}
        onChange={(e) => setAbout(e.target.value)}
      />
    </SignDialog>
  )
}
