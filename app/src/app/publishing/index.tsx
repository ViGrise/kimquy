import { useState } from "react"
import { Trans, useTranslation } from "react-i18next"
import { Link } from "react-router"
import { CatalogLabel } from "@/components/CatalogLabel"
import { Button, Empty, Loading, Note, Page, Panel, PanelTitle, Problem } from "@/components/ui"
import { catalogPath } from "@/config/router"
import { useNode } from "@/services/node/node.hook"
import type { Catalog } from "@/services/node/node.type"
import { NAMES_SHOWN } from "@/services/publishing/publishing.constant"
import { useFolders, useRemoveFolder } from "@/services/publishing/publishing.hook"
import type { Folder, Names } from "@/services/publishing/publishing.type"
import { catalogName } from "@/utils/catalog"
import { CatalogDialog, FileDialog, FolderDialog } from "./components/dialogs"

type Open = "catalog" | "file" | "folder" | undefined

export default function PublishingPage() {
  const { t } = useTranslation()
  const { overview } = useNode()
  const signed = overview.catalogs.filter((c) => c.published)
  const mine = signed.filter((c) => c.kind === "content")
  const [open, setOpen] = useState<Open>()
  const close = () => setOpen(undefined)
  return (
    <Page
      title={t("publishing.title")}
      note={t("publishing.note")}
      actions={
        signed.length > 0 && (
          <>
            <Button onClick={() => setOpen("catalog")}>{t("publishing.catalog.title")}</Button>
            {mine.length > 0 && (
              <Button look='main' onClick={() => setOpen("file")}>
                {t("publishing.file.title")}
              </Button>
            )}
          </>
        )
      }
    >
      {signed.length === 0 ? (
        <Panel>
          <Empty title={t("publishing.first.title")}>
            <p className='max-w-prose text-muted'>{t("publishing.first.text")}</p>
            <Button look='main' onClick={() => setOpen("catalog")}>
              {t("publishing.catalog.title")}
            </Button>
          </Empty>
        </Panel>
      ) : (
        <>
          <Panel>
            <PanelTitle>{t("publishing.yours")}</PanelTitle>
            <ul>
              {signed.map((catalog) => (
                <li
                  key={catalog.id}
                  className='flex items-center justify-between gap-4 border-b border-line-soft py-1.5 last:border-0'
                >
                  <CatalogLabel>
                    <Link to={catalogPath(catalog.id)} className='font-semibold hover:text-accent'>
                      {catalogName(catalog, catalog.id)}
                    </Link>
                  </CatalogLabel>
                  <span className='text-muted'>
                    {t(`publishing.lists.${catalog.kind ?? "content"}`, { count: catalog.entries })}
                  </span>
                </li>
              ))}
            </ul>
          </Panel>
          {mine.length > 0 && (
            <Folders catalogs={overview.catalogs} add={() => setOpen("folder")} />
          )}
        </>
      )}
      {open === "catalog" && <CatalogDialog close={close} />}
      {open === "file" && <FileDialog catalogs={mine} close={close} />}
      {open === "folder" && <FolderDialog catalogs={mine} close={close} />}
    </Page>
  )
}

function Folders({ catalogs, add }: { catalogs: Catalog[]; add: () => void }) {
  const { t } = useTranslation()
  const folders = useFolders()
  const remove = useRemoveFolder()
  return (
    <Panel>
      <div className='flex flex-wrap items-start justify-between gap-3'>
        <PanelTitle note={t("publishing.folders.note")}>{t("publishing.folders.title")}</PanelTitle>
        <Button onClick={add}>{t("publishing.folders.add")}</Button>
      </div>
      {folders.error && <Problem>{folders.error.message}</Problem>}
      {folders.isPending && <Loading text={t("publishing.folders.loading")} />}
      {folders.data?.length === 0 && <p className='text-muted'>{t("publishing.folders.none")}</p>}
      <div className='flex flex-col gap-3'>
        {folders.data?.map((folder) => (
          <article key={folder.path} className='flex flex-col gap-2'>
            <div className='flex flex-wrap items-center justify-between gap-3'>
              <div className='min-w-0'>
                <h3 className='font-semibold break-all'>
                  <bdi>{folder.path}</bdi>
                </h3>
                <p className='text-sm text-muted'>
                  {t("publishing.folders.published", {
                    count: folder.published,
                    catalog: catalogName(
                      catalogs.find((c) => c.id === folder.catalog),
                      folder.catalog,
                    ),
                  })}
                </p>
              </div>
              <Button
                loading={remove.isPending && remove.variables?.path === folder.path}
                onClick={() =>
                  remove.mutate({ path: folder.path, done: t("publishing.folders.removed") })
                }
              >
                {t("publishing.folders.remove")}
              </Button>
            </div>
            <FolderNotes folder={folder} />
          </article>
        ))}
      </div>
      {remove.error && <Problem>{remove.error.message}</Problem>}
    </Panel>
  )
}

function FolderNotes({ folder }: { folder: Folder }) {
  const { t } = useTranslation()
  if (folder.error) return <Note tone='bad' title={folder.error} />
  const names = ({ first, total }: Names) =>
    first.slice(0, NAMES_SHOWN).join(", ") +
    (total > NAMES_SHOWN ? t("publishing.folders.andMore", { count: total - NAMES_SHOWN }) : "")
  return (
    <>
      {folder.pending.total > 0 && (
        <Note tone='warn' title={t("publishing.folders.pending", { count: folder.pending.total })}>
          <p className='wrap-anywhere'>
            <Trans
              i18nKey='publishing.folders.pendingText'
              values={{ names: names(folder.pending) }}
              components={{ code: <code /> }}
            />
          </p>
        </Note>
      )}
      {folder.skipped.total > 0 && (
        <Note tone='warn' title={t("publishing.folders.skipped", { count: folder.skipped.total })}>
          <p className='wrap-anywhere'>{names(folder.skipped)}</p>
        </Note>
      )}
      {folder.waiting.total > 0 && (
        <p className='text-sm text-muted'>
          {t("publishing.folders.waiting", { count: folder.waiting.total })}
        </p>
      )}
    </>
  )
}
