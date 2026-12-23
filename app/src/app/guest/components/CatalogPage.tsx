import { useTranslation } from "react-i18next"
import { useParams } from "react-router"
import { CATALOG_ICON } from "@/components/CatalogLabel"
import { FolderRows } from "@/components/FolderTree"
import { SpreadBar } from "@/components/SpreadBar"
import { Button, Loading, Page, Panel, PanelTitle, Problem } from "@/components/ui"
import { ROUTER } from "@/config/router"
import { useCopy } from "@/hooks/useCopy"
import { useGuestCatalogs, useGuestFolder, useGuestHealth } from "@/services/guest/guest.hook"
import type { GuestCatalog } from "@/services/guest/guest.type"
import { number, size } from "@/utils/format"
import { Fact } from "./Fact"
import { COLUMNS, FileRow, FileTable } from "./FileTable"

/** What a catalog is, how safe its files are, and the files. */
export function CatalogPage() {
  const { t } = useTranslation()
  const { id = "" } = useParams()
  const copy = useCopy()
  const catalogs = useGuestCatalogs()
  const catalog = catalogs.data?.find((c) => c.id === id)
  const back = { to: ROUTER.OVERVIEW, text: t("catalogs.title") }
  if (!catalog) {
    return (
      <Page title={catalogs.isPending ? t("catalogs.title") : t("notFound.title")} back={back}>
        {catalogs.isPending && <Loading text={t("explore.loadingCatalogs")} />}
        {catalogs.error && <Problem>{catalogs.error.message}</Problem>}
      </Page>
    )
  }
  return (
    <Page key={id} title={catalog.name} icon={CATALOG_ICON} back={back} note={catalog.description}>
      <div className='flex flex-wrap gap-2.5'>
        <Panel className='flex-[1_1_320px]'>
          <PanelTitle>{t("catalog.about.title")}</PanelTitle>
          <dl className='grid grid-cols-[max-content_1fr] gap-x-6 gap-y-1'>
            <Fact name={t("catalog.about.contact")}>{catalog.contact}</Fact>
            {catalog.homepage && (
              <Fact name={t("catalog.about.homepage")}>
                <Homepage address={catalog.homepage} />
              </Fact>
            )}
            {catalog.languages.length > 0 && (
              <Fact name={t("catalog.about.languages")}>{catalog.languages.join(", ")}</Fact>
            )}
            <Fact name={t("catalog.files.title")}>
              {t("catalog.health.files", { count: catalog.files, size: size(catalog.bytes) })}
            </Fact>
          </dl>
        </Panel>
        <Panel className='flex-[1_1_320px]'>
          <PanelTitle note={t("guest.helpText")}>{t("guest.help")}</PanelTitle>
          <code className='mb-2 block text-sm break-all'>{id}</code>
          <Button onClick={() => copy(id, t("catalog.idCopied"))}>{t("catalog.copyId")}</Button>
        </Panel>
      </div>
      <Health catalog={catalog} />
      {catalog.files > 0 && (
        <Panel>
          <PanelTitle note={t("catalog.files.count", { count: catalog.files })}>
            {t("catalog.files.title")}
          </PanelTitle>
          <Files catalog={catalog} />
        </Panel>
      )}
    </Page>
  )
}

/** A link to an address its publisher wrote, which only the web's own schemes make one. */
const Homepage = ({ address }: { address: string }) =>
  /^https?:\/\//i.test(address) ? (
    <a href={address} target='_blank' rel='noreferrer nofollow' className='text-accent underline'>
      {address}
    </a>
  ) : (
    address
  )

function Health({ catalog }: { catalog: GuestCatalog }) {
  const { t } = useTranslation()
  const { data: health, error } = useGuestHealth(catalog.id)
  if (catalog.files === 0 || health?.checked === 0) return null
  if (!health) {
    return (
      <Panel>
        <PanelTitle>{t("catalog.health.title")}</PanelTitle>
        {error ? <Problem>{error.message}</Problem> : <Loading text={t("catalog.pieces.asking")} />}
      </Panel>
    )
  }
  return (
    <Panel>
      <PanelTitle
        note={
          health.checked < catalog.files
            ? t("catalog.health.sample", {
                checked: number(health.checked),
                files: number(catalog.files),
              })
            : t("catalog.health.all", { count: catalog.files })
        }
      >
        {t("catalog.health.title")}
      </PanelTitle>
      <SpreadBar spread={health.spread} checked={health.checked} />
    </Panel>
  )
}

const Files = ({ catalog }: { catalog: GuestCatalog }) => (
  <FileTable>
    <FolderRows
      {...COLUMNS}
      useContents={(path) => useGuestFolder(catalog.id, path)}
      row={(file, depth) => <FileRow key={file.content} file={file} depth={depth} />}
    />
  </FileTable>
)
