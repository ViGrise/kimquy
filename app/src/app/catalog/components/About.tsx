import { type ReactNode, useState } from "react"
import { useTranslation } from "react-i18next"
import { Button, Loading, Panel, PanelTitle, Pill, Problem } from "@/components/ui"
import { useDetails } from "@/services/catalogs/catalogs.hook"
import type { Signer } from "@/services/catalogs/catalogs.type"
import type { Catalog } from "@/services/node/node.type"
import {
  AddSignerDialog,
  AskDialog,
  EditDialog,
  RecoverDialog,
  RequestOwnerDialog,
  RevokeDialog,
  RotateDialog,
  TransferDialog,
} from "./dialogs"

type Open =
  "edit" | "add" | "ask" | "rotate" | "transfer" | "request" | "recover" | Signer | undefined

/** What a catalog says about itself and who publishes in it, with what this node may change. */
export function About({ catalog }: { catalog: Catalog }) {
  const { t } = useTranslation()
  const details = useDetails(catalog.id)
  const [open, setOpen] = useState<Open>()
  const close = () => setOpen(undefined)
  if (!details.data) {
    // Until a node that has the catalog answers, the pieces panel says so.
    if (!catalog.kind) return null
    return (
      <Panel>
        {details.error ? (
          <Problem>{details.error.message}</Problem>
        ) : (
          <Loading text={t("catalog.about.loading")} />
        )}
      </Panel>
    )
  }
  const { owned, signers, ...about } = details.data
  const publishes = signers.some((signer) => signer.thisNode)
  return (
    <Panel>
      <div className='flex flex-wrap items-start justify-between gap-3'>
        <PanelTitle>{t("catalog.about.title")}</PanelTitle>
        <div className='flex flex-wrap gap-2'>
          {owned ? (
            <>
              <Button onClick={() => setOpen("edit")}>{t("catalog.about.edit")}</Button>
              <Button onClick={() => setOpen("rotate")}>{t("catalog.about.rotate")}</Button>
              <Button onClick={() => setOpen("transfer")}>{t("catalog.about.transfer")}</Button>
            </>
          ) : (
            <>
              {!publishes && (
                <Button onClick={() => setOpen("ask")}>{t("catalog.about.askToPublish")}</Button>
              )}
              <Button onClick={() => setOpen("request")}>{t("catalog.about.request")}</Button>
              <Button onClick={() => setOpen("recover")}>{t("catalog.about.recover")}</Button>
            </>
          )}
        </div>
      </div>
      <dl className='grid grid-cols-[max-content_1fr] gap-x-6 gap-y-1'>
        <Fact name={t("catalog.about.description")}>{about.description}</Fact>
        <Fact name={t("catalog.about.contact")}>{about.contact}</Fact>
        <Fact name={t("catalog.about.homepage")}>{about.homepage}</Fact>
        <Fact name={t("catalog.about.languages")}>{about.languages.join(", ")}</Fact>
      </dl>
      <div className='mt-4 flex flex-wrap items-center justify-between gap-3'>
        <h3 className='font-semibold'>{t("catalog.about.signers")}</h3>
        {owned && <Button onClick={() => setOpen("add")}>{t("catalog.about.add")}</Button>}
      </div>
      <ul>
        {signers.map((signer) => (
          <li
            key={signer.key}
            className='flex min-h-control flex-wrap items-center justify-between gap-3 border-b border-line-soft py-1.5 last:border-0'
          >
            <span className='flex min-w-0 flex-wrap items-center gap-2'>
              {!(signer.owner && signer.label === "owner") && (
                <span className='font-semibold wrap-anywhere'>{signer.label}</span>
              )}
              <code className='text-sm text-muted' title={signer.key}>
                {signer.key.slice(0, 12)}
              </code>
              {signer.owner && <Pill tone='good'>{t("catalog.about.owner")}</Pill>}
              {signer.thisNode && <Pill tone='good'>{t("catalog.about.thisNode")}</Pill>}
              {!signer.published && (
                <span className='text-sm text-muted'>{t("catalog.about.nothingYet")}</span>
              )}
            </span>
            {owned && !signer.owner && (
              <Button onClick={() => setOpen(signer)}>{t("catalog.about.revoke")}</Button>
            )}
          </li>
        ))}
      </ul>
      {open === "edit" && <EditDialog catalog={catalog.id} details={details.data} close={close} />}
      {open === "add" && <AddSignerDialog catalog={catalog.id} close={close} />}
      {open === "ask" && <AskDialog catalog={catalog.id} close={close} />}
      {open === "rotate" && <RotateDialog catalog={catalog.id} close={close} />}
      {open === "transfer" && <TransferDialog catalog={catalog.id} close={close} />}
      {open === "request" && (
        <RequestOwnerDialog catalog={catalog.id} name={about.name} close={close} />
      )}
      {open === "recover" && <RecoverDialog catalog={catalog.id} name={about.name} close={close} />}
      {typeof open === "object" && (
        <RevokeDialog catalog={catalog.id} signer={open} close={close} />
      )}
    </Panel>
  )
}

function Fact({ name, children }: { name: string; children: ReactNode }) {
  const { t } = useTranslation()
  return (
    <>
      <dt className='text-muted'>{name}</dt>
      <dd className='wrap-anywhere'>
        {children || <span className='text-muted'>{t("catalog.about.none")}</span>}
      </dd>
    </>
  )
}
