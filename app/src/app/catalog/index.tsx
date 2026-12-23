import { useState } from "react"
import { useTranslation } from "react-i18next"
import { useNavigate, useParams } from "react-router"
import { CATALOG_ICON } from "@/components/CatalogLabel"
import { PublishFileButton, takesFiles } from "@/components/PublishButtons"
import { ActionButton, Button, Modal, Page, type PageTab, PageTabs } from "@/components/ui"
import { ROUTER, catalogPath } from "@/config/router"
import { useCopy } from "@/hooks/useCopy"
import { useUnfollow } from "@/services/catalogs/catalogs.hook"
import { useNode, useStatus } from "@/services/node/node.hook"
import type { Catalog } from "@/services/node/node.type"
import { useFolders } from "@/services/publishing/publishing.hook"
import { catalogName } from "@/utils/catalog"
import { size } from "@/utils/format"
import { About } from "./components/About"
import { Files } from "./components/Files"
import { Folders } from "./components/Folders"
import { Holders } from "./components/Holders"
import { Overview } from "./components/Overview"

export default function CatalogPage() {
  const { t } = useTranslation()
  const { id = "", tab } = useParams()
  const { overview } = useNode()
  const holders = useStatus(id).data?.holders.length
  const copy = useCopy()
  const catalog = overview.catalogs.find((c) => c.id === id)
  const own = !!catalog && takesFiles(catalog)
  const folders = useFolders({ enabled: own }).data?.filter((folder) => folder.catalog === id)
  const [leaving, setLeaving] = useState(false)
  const back = { to: ROUTER.CATALOGS, text: t("catalogs.title") }
  if (!catalog) {
    return (
      <Page title={t("catalog.notFollowed")} back={back}>
        <p className='text-muted'>{t("catalog.notFollowedText", { id })}</p>
      </Page>
    )
  }
  const { kind, entries } = catalog
  const tabs: PageTab[] = [{ to: catalogPath(id), name: t("catalog.tabs.overview") }]
  if (kind === "content") {
    tabs.push(
      { to: catalogPath(id, "files"), name: t("catalog.tabs.files"), count: entries },
      { to: catalogPath(id, "holders"), name: t("catalog.tabs.holders"), count: holders },
    )
  }
  if (own) {
    const count = folders?.length
    tabs.push({ to: catalogPath(id, "folders"), name: t("catalog.tabs.folders"), count })
  }
  // A catalog tells about itself once a node that has it answered.
  if (kind) tabs.push({ to: catalogPath(id, "about"), name: t("catalog.tabs.about") })
  return (
    <Page
      key={id}
      title={catalogName(catalog, id)}
      icon={CATALOG_ICON}
      back={back}
      note={catalog.published ? t("catalog.signedHere") : t("catalog.signedByPublisher")}
      actions={
        <>
          <Button onClick={() => copy(id, t("catalog.idCopied"))}>{t("catalog.copyId")}</Button>
          {catalog.followed && (
            <Button onClick={() => setLeaving(true)}>{t("catalog.unfollow")}</Button>
          )}
          {own && <PublishFileButton look='main' catalogs={[catalog]} />}
        </>
      }
    >
      <PageTabs label={catalogName(catalog, id)} tabs={tabs} />
      {tab === "files" && kind === "content" ? (
        <Files catalog={catalog} />
      ) : tab === "holders" && kind === "content" ? (
        <Holders catalog={catalog} />
      ) : tab === "folders" && own ? (
        <Folders catalog={catalog} />
      ) : tab === "about" && kind ? (
        <About catalog={catalog} />
      ) : (
        <Overview catalog={catalog} />
      )}
      {leaving && <LeaveDialog catalog={catalog} close={() => setLeaving(false)} />}
    </Page>
  )
}

function LeaveDialog({ catalog, close }: { catalog: Catalog; close: () => void }) {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const unfollow = useUnfollow()
  return (
    <Modal
      title={t("catalog.leave.title", { name: catalogName(catalog, catalog.id) })}
      close={close}
    >
      <p className='mb-4'>{t("catalog.leave.text", { space: size(catalog.quota) })}</p>
      <div className='flex justify-end gap-2'>
        <Button onClick={close}>{t("catalog.leave.keep")}</Button>
        <ActionButton
          look='danger'
          action={async () => {
            await unfollow.mutateAsync({ catalog: catalog.id, done: t("catalog.leave.done") })
            navigate(ROUTER.CATALOGS)
          }}
        >
          {t("catalog.unfollow")}
        </ActionButton>
      </div>
    </Modal>
  )
}
