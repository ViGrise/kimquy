import { useState } from "react"
import { useTranslation } from "react-i18next"
import { Button, Field, Icon, Loading, Modal, Problem } from "@/components/ui"
import { useFolder } from "@/services/catalogs/catalogs.hook"
import type { Catalog } from "@/services/node/node.type"
import { catalogName } from "@/utils/catalog"

/** A folder of a catalog: one picked from those that are there, or a new one that is typed. */
export function CatalogFolderField({
  catalog,
  value,
  change,
}: {
  catalog: Catalog
  value: string
  change: (folder: string) => void
}) {
  const { t } = useTranslation()
  const [picking, setPicking] = useState(false)
  return (
    <div className='flex flex-col gap-1'>
      <div className='flex items-end gap-2'>
        <Field
          label={t("publishing.file.folder")}
          value={value}
          onChange={(e) => change(e.target.value)}
        />
        <Button className='shrink-0' onClick={() => setPicking(true)}>
          {t("publishing.path.browse")}
        </Button>
      </div>
      <span className='text-sm text-muted'>{t("publishing.file.folderNote")}</span>
      {picking && (
        <PickDialog
          catalog={catalog}
          from={value.split("/").filter(Boolean).join("/")}
          close={() => setPicking(false)}
          choose={(folder) => {
            change(folder)
            setPicking(false)
          }}
        />
      )}
    </div>
  )
}

/** Shows the folders of a catalog, one folder at a time, to pick one. */
function PickDialog({
  catalog,
  from,
  close,
  choose,
}: {
  catalog: Catalog
  /** The folder to begin in. */
  from: string
  close: () => void
  choose: (folder: string) => void
}) {
  const { t } = useTranslation()
  const [at, setAt] = useState(from)
  const { data, error, isPending, hasNextPage, isFetchingNextPage, fetchNextPage } = useFolder(
    catalog.id,
    at,
  )
  const pages = data?.pages ?? []
  const folders = pages.flatMap((page) => page.folders)
  // The files of a folder come after its folders.
  const more = hasNextPage && pages.at(-1)?.files.length === 0
  return (
    <Modal title={t("browse.inCatalog", { name: catalogName(catalog, catalog.id) })} close={close}>
      <div className='flex flex-col gap-3'>
        <div className='flex items-center gap-2'>
          <Button
            disabled={!at}
            onClick={() => setAt(at.includes("/") ? at.slice(0, at.lastIndexOf("/")) : "")}
          >
            <Icon name='up' />
            {t("browse.up")}
          </Button>
          <bdi className='min-w-0 flex-1 text-sm break-all'>{at || t("browse.top")}</bdi>
        </div>
        {error && <Problem>{error.message}</Problem>}
        <ul
          aria-label={at || t("browse.top")}
          className='h-64 overflow-y-auto border border-line-strong'
        >
          {folders.map(({ name }) => (
            <li key={name}>
              <button
                type='button'
                className='flex min-h-control w-full items-center gap-2 px-2 text-start hover:bg-paper'
                onClick={() => setAt(at ? `${at}/${name}` : name)}
              >
                <span className='shrink-0 text-accent'>
                  <Icon name='folder' />
                </span>
                <bdi className='min-w-0 truncate'>{name}</bdi>
              </button>
            </li>
          ))}
          {isPending && (
            <li className='p-2'>
              <Loading text={t("browse.loading")} />
            </li>
          )}
          {data && folders.length === 0 && (
            <li className='p-2 text-muted'>{t("browse.noFolders")}</li>
          )}
          {more && (
            <li className='p-2'>
              <Button loading={isFetchingNextPage} onClick={() => void fetchNextPage()}>
                {t("catalog.files.more")}
              </Button>
            </li>
          )}
        </ul>
        <div className='flex justify-end gap-2'>
          <Button onClick={close}>{t("common.cancel")}</Button>
          <Button look='main' onClick={() => choose(at)}>
            {t("publishing.path.choose")}
          </Button>
        </div>
      </div>
    </Modal>
  )
}
