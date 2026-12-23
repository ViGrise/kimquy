import { useState } from "react"
import { useTranslation } from "react-i18next"
import { AddFilesDialog, FolderDialog, PlaceFolderDialog } from "@/components/PublishDialogs"
import { Button, Loading, Note, Panel, PanelTitle, Problem } from "@/components/ui"
import { useClient } from "@/providers/ClientProvider"
import type { Catalog } from "@/services/node/node.type"
import { NAMES_SHOWN } from "@/services/publishing/publishing.constant"
import { useFolders, useRemoveFolder } from "@/services/publishing/publishing.hook"
import type { Folder, Names } from "@/services/publishing/publishing.type"
import { LicensesDialog } from "./LicensesDialog"

/** The folders whose files are published in a catalog of this node. */
export function Folders({ catalog }: { catalog: Catalog }) {
  const { t } = useTranslation()
  const folders = useFolders()
  const remove = useRemoveFolder()
  const [adding, setAdding] = useState(false)
  const { send } = useClient()
  const [filling, setFilling] = useState<Folder>()
  const [placing, setPlacing] = useState<Folder>()
  const [declaring, setDeclaring] = useState<Folder>()
  const own = folders.data?.filter((folder) => folder.catalog === catalog.id)
  return (
    <Panel>
      <div className='flex flex-wrap items-start justify-between gap-3'>
        <PanelTitle note={t("publishing.folders.note")}>{t("publishing.folders.title")}</PanelTitle>
        <Button onClick={() => setAdding(true)}>{t("publishing.folders.add")}</Button>
      </div>
      {folders.error && <Problem>{folders.error.message}</Problem>}
      {folders.isPending && <Loading text={t("publishing.folders.loading")} />}
      {own?.length === 0 && <p className='text-muted'>{t("publishing.folders.none")}</p>}
      <div className='flex flex-col gap-3'>
        {own?.map((folder) => (
          <article key={folder.path} className='flex flex-col gap-2'>
            <div className='flex flex-wrap items-center justify-between gap-3'>
              <div className='min-w-0'>
                <h3 className='font-semibold break-all'>
                  <bdi>{folder.path}</bdi>
                </h3>
                <p className='text-sm text-muted'>
                  {t("publishing.lists.content", { count: folder.published })}
                </p>
                {folder.into && (
                  <p className='text-sm text-muted'>
                    {t("publishing.file.folder")} <bdi className='text-ink'>{folder.into}</bdi>
                  </p>
                )}
              </div>
              <div className='flex flex-wrap gap-1.5'>
                {send && !folder.error && (
                  <Button onClick={() => setFilling(folder)}>{t("upload.addFiles")}</Button>
                )}
                {!folder.error && (
                  <Button onClick={() => setDeclaring(folder)}>
                    {t("publishing.folders.licenses")}
                  </Button>
                )}
                <Button onClick={() => setPlacing(folder)}>{t("publishing.file.folder")}</Button>
                <Button
                  loading={remove.isPending && remove.variables?.path === folder.path}
                  onClick={() =>
                    remove.mutate({ path: folder.path, done: t("publishing.folders.removed") })
                  }
                >
                  {t("publishing.folders.remove")}
                </Button>
              </div>
            </div>
            <FolderNotes folder={folder} />
          </article>
        ))}
      </div>
      {remove.error && <Problem>{remove.error.message}</Problem>}
      {declaring && <LicensesDialog folder={declaring} close={() => setDeclaring(undefined)} />}
      {filling && <AddFilesDialog folder={filling} close={() => setFilling(undefined)} />}
      {placing && (
        <PlaceFolderDialog catalog={catalog} folder={placing} close={() => setPlacing(undefined)} />
      )}
      {adding && <FolderDialog catalogs={[catalog]} close={() => setAdding(false)} />}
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
            {t("publishing.folders.pendingText", { names: names(folder.pending) })}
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
