import { type ReactNode, useId } from "react"
import { Trans, useTranslation } from "react-i18next"
import { Link, useSearchParams } from "react-router"
import { PublishFolderButton } from "@/components/PublishButtons"
import { Empty, Loading, Page, Panel, Problem, SelectBox } from "@/components/ui"
import { catalogPath, filesPath, settingsPath } from "@/config/router"
import { useFileRoots } from "@/services/files/files.hook"
import type { FileRoot } from "@/services/files/files.type"
import { useNode } from "@/services/node/node.hook"
import { leftToRight } from "@/utils/format"
import { Browser } from "./components/Browser"
import { useRootName } from "./useRootName"

/** The files on the node's machine, in its publish folders and the folders of `files.folders`. */
export default function FilesPage() {
  const { t } = useTranslation()
  const { overview } = useNode()
  const [search, setSearch] = useSearchParams()
  const roots = useFileRoots()
  const named = search.get("root")
  // Without a name, or with that of a folder that is no longer managed, the first one shows.
  const found = roots.data?.find((one) => one.path === named)
  const root = found ?? roots.data?.[0]
  const at = (found && search.get("path")) || ""

  let content: ReactNode
  if (!roots.data) {
    content = (
      <Panel>
        {roots.error ? (
          <Problem>{roots.error.message}</Problem>
        ) : (
          <Loading text={t("publishing.folders.loading")} />
        )}
      </Panel>
    )
  } else if (!root) {
    content = (
      <Panel>
        <Empty title={t("files.none")}>
          <p className='max-w-prose text-muted'>{t("files.noneText")}</p>
        </Empty>
      </Panel>
    )
  } else {
    content = (
      <>
        <RootLine
          root={root}
          roots={roots.data}
          change={(path) => setSearch(new URLSearchParams({ root: path }))}
        />
        {root.error ? (
          <Panel>
            <Problem>{root.error}</Problem>
          </Panel>
        ) : (
          // What is picked belongs to one folder.
          <Browser key={filesPath(root.path, at)} root={root} roots={roots.data} at={at} />
        )}
      </>
    )
  }
  return (
    <Page
      fill
      title={t("layout.nav.files")}
      note={
        <Trans
          i18nKey='files.note'
          components={{
            settings: <Link to={settingsPath("files")} className='font-semibold text-accent' />,
          }}
        />
      }
      actions={<PublishFolderButton catalogs={overview.catalogs} />}
    >
      {content}
    </Page>
  )
}

/** Which folder is shown, and where its files are published. */
function RootLine({
  root,
  roots,
  change,
}: {
  root: FileRoot
  roots: FileRoot[]
  change: (path: string) => void
}) {
  const { t } = useTranslation()
  const id = useId()
  const nameOf = useRootName()
  return (
    <div className='flex flex-wrap items-center gap-x-3 gap-y-1'>
      <span id={id} className='sr-only'>
        {t("publishing.folder.folder")}
      </span>
      <SelectBox
        labelledBy={id}
        icon='disk'
        value={root.path}
        options={roots.map((one) => {
          const name = nameOf(one)
          const path = leftToRight(one.path)
          return [one.path, name ? `${path} (${name})` : path]
        })}
        change={change}
        className='w-auto max-w-full min-w-0'
      />
      <span className='text-sm text-muted'>
        {root.publishes ? (
          <Trans
            i18nKey='files.publishedIn'
            values={{ name: nameOf(root) }}
            components={{
              catalog: (
                <Link
                  to={catalogPath(root.publishes.catalog, "folders")}
                  className='font-semibold text-accent'
                />
              ),
            }}
          />
        ) : (
          t("files.notPublished")
        )}
      </span>
    </div>
  )
}
