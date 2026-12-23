import { useState } from "react"
import toast from "react-hot-toast"
import { useTranslation } from "react-i18next"
import { RecoverDialog, SignDialog } from "@/app/catalog/components/dialogs"
import { PathField } from "@/components/PathField"
import { Button, Loading, Note, Pill, Problem } from "@/components/ui"
import { useCheckRecoveryKey, useKeys } from "@/services/keys/keys.hook"
import type { CatalogKey } from "@/services/keys/keys.type"
import { useNode } from "@/services/node/node.hook"
import { ago } from "@/utils/format"

/** The keys on this node, and whether their backups were checked. */
export function Keys() {
  const { t } = useTranslation()
  const { overview } = useNode()
  const keys = useKeys()
  if (!keys.data) {
    return keys.error ? (
      <Problem>{keys.error.message}</Problem>
    ) : (
      <Loading text={t("keys.loading")} />
    )
  }
  return (
    <div className='flex flex-col gap-6'>
      <section className='flex flex-col gap-1'>
        <h2 className='font-display text-lg font-bold'>{t("keys.catalogs.title")}</h2>
        <p className='max-w-prose text-sm text-muted'>{t("keys.catalogs.note")}</p>
        {keys.data.catalogs.length === 0 && (
          <p className='mt-2 text-muted'>{t("keys.catalogs.none")}</p>
        )}
        {keys.data.catalogs.map((one) => (
          <KeyRow key={one.id} held={one} />
        ))}
      </section>
      <section className='flex flex-col gap-1'>
        <h2 className='font-display text-lg font-bold'>{t("keys.node.title")}</h2>
        <p className='max-w-prose text-sm text-muted'>{t("keys.node.note")}</p>
        <Facts
          facts={[
            [t("network.nodeId"), overview.publicKey],
            [t("keys.file"), keys.data.nodeKey],
          ]}
        />
      </section>
    </div>
  )
}

function KeyRow({ held }: { held: CatalogKey }) {
  const { t } = useTranslation()
  const [open, setOpen] = useState<"check" | "replace">()
  const close = () => setOpen(undefined)
  const { recovery } = held
  const name = held.name || held.id
  return (
    <article className='flex flex-col gap-2 border-b border-line-soft py-3 last:border-0'>
      <div className='flex flex-wrap items-center justify-between gap-2'>
        <h3 className='flex min-w-0 flex-wrap items-center gap-2 font-semibold break-all'>
          <bdi>{name}</bdi>
          <Pill tone={held.role === "owner" ? "good" : "neutral"}>
            {t(`keys.role.${held.role}`)}
          </Pill>
        </h3>
        {recovery && (
          <div className='flex flex-wrap gap-2'>
            <Button onClick={() => setOpen("check")}>{t("keys.check.open")}</Button>
            <Button onClick={() => setOpen("replace")}>{t("catalog.about.rotate")}</Button>
          </div>
        )}
      </div>
      {recovery && recovery.checked === null && (
        <Note tone='warn' title={t("keys.unchecked.title")}>
          <p className='text-sm'>{t("keys.unchecked.text")}</p>
        </Note>
      )}
      {recovery?.file && (
        <p className='text-sm text-warn-ink'>
          {t("keys.stillHere")} <bdi className='break-all'>{recovery.file}</bdi>
        </p>
      )}
      <Facts
        facts={[
          ...(recovery?.checked
            ? [[t("keys.checked"), ago(recovery.checked)] as [string, string]]
            : []),
          [t("keys.keyId"), held.key],
          [t("keys.folder"), held.folder],
        ]}
      />
      {open === "check" && <CheckDialog catalog={held.id} name={name} close={close} />}
      {open === "replace" && <RecoverDialog catalog={held.id} name={name} owned close={close} />}
    </article>
  )
}

/** Asks for a copy of the recovery key, which the node compares with the catalog. */
function CheckDialog({
  catalog,
  name,
  close,
}: {
  catalog: string
  name: string
  close: () => void
}) {
  const { t } = useTranslation()
  const check = useCheckRecoveryKey(catalog)
  const [copy, setCopy] = useState("")
  return (
    <SignDialog
      title={t("keys.check.title", { name })}
      close={close}
      submit={t("keys.check.submit")}
      disabled={!copy.trim()}
      action={async () => {
        await check.mutateAsync(copy.trim())
        toast.success(t("keys.check.done"))
      }}
    >
      <p>{t("keys.check.text")}</p>
      <PathField label={t("catalog.recover.key")} kind='file' value={copy} change={setCopy} />
    </SignDialog>
  )
}

const Facts = ({ facts }: { facts: [name: string, value: string][] }) => (
  <dl className='grid grid-cols-[max-content_minmax(0,1fr)] gap-x-5 gap-y-1 text-sm'>
    {facts.map(([name, value]) => (
      <div key={name} className='contents'>
        <dt className='text-muted'>{name}</dt>
        <dd className='break-all'>
          <bdi>{value}</bdi>
        </dd>
      </div>
    ))}
  </dl>
)
