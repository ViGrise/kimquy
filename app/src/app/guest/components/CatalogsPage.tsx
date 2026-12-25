import { type FormEvent, useState } from "react"
import { useTranslation } from "react-i18next"
import { Link } from "react-router"
import { CatalogLabel } from "@/components/CatalogLabel"
import {
  Button,
  type Column,
  DataTable,
  Empty,
  Loading,
  Page,
  Panel,
  PanelTitle,
  Problem,
} from "@/components/ui"
import { INPUT_CLASS } from "@/components/ui/Field"
import { catalogPath } from "@/config/router"
import { useGuestCatalogs, useGuestSearch } from "@/services/guest/guest.hook"
import type { GuestCatalog } from "@/services/guest/guest.type"
import { number, size } from "@/utils/format"
import { Fact } from "./Fact"
import { FileRow, FileTable } from "./FileTable"

/** The catalogs the node shows, and a search in them. */
export function CatalogsPage() {
  const { t } = useTranslation()
  const [typed, setTyped] = useState("")
  const [words, setWords] = useState("")
  const search = (event: FormEvent) => {
    event.preventDefault()
    setWords(typed.trim())
  }
  return (
    <Page title={t("catalogs.title")} note={t("guest.note")}>
      <Panel>
        <form onSubmit={search} className='mb-3 flex gap-1.5'>
          <input
            type='search'
            value={typed}
            aria-label={t("explore.search")}
            onChange={(event) => {
              setTyped(event.target.value)
              if (!event.target.value) setWords("")
            }}
            className={INPUT_CLASS}
          />
          <Button look='main' type='submit' className='shrink-0'>
            {t("explore.search")}
          </Button>
        </form>
        {words ? <Found words={words} /> : <Catalogs />}
      </Panel>
      <Feeds />
    </Page>
  )
}

/** The addresses at which other programs read the same catalogs. */
const FEEDS = [
  ["OPDS", "/opds"],
  ["OAI-PMH", "/oai"],
] as const

function Feeds() {
  const { t } = useTranslation()
  return (
    <Panel>
      <PanelTitle note={t("guest.feedsNote")}>{t("guest.feeds")}</PanelTitle>
      <dl className='grid grid-cols-[max-content_1fr] gap-x-6 gap-y-1'>
        {FEEDS.map(([name, path]) => (
          <Fact key={name} name={name}>
            <code className='text-sm break-all'>{window.location.origin + path}</code>
          </Fact>
        ))}
      </dl>
    </Panel>
  )
}

function Catalogs() {
  const { t } = useTranslation()
  const catalogs = useGuestCatalogs()
  if (catalogs.error) return <Problem>{catalogs.error.message}</Problem>
  if (catalogs.isPending) return <Loading text={t("explore.loadingCatalogs")} />
  if (catalogs.data.length === 0) return <Empty title={t("guest.empty")} />
  const columns: Column<GuestCatalog>[] = [
    {
      id: "name",
      name: t("catalogs.column.catalog"),
      value: (c) => c.name,
      cell: (c) => (
        <CatalogLabel>
          <Link to={catalogPath(c.id)} className='hover:text-accent'>
            {c.name}
          </Link>
          {c.description && (
            <span className='block text-sm font-normal text-muted'>{c.description}</span>
          )}
        </CatalogLabel>
      ),
      className: "w-[60%]",
    },
    {
      id: "files",
      name: t("catalog.files.title"),
      number: true,
      value: (c) => c.files,
      cell: (c) => number(c.files),
    },
    {
      id: "size",
      name: t("explore.column.size"),
      number: true,
      value: (c) => c.bytes,
      cell: (c) => size(c.bytes),
    },
  ]
  return (
    <DataTable
      id='guest-catalogs'
      columns={columns}
      rows={catalogs.data}
      rowKey={(c) => c.id}
      minWidth={420}
    />
  )
}

function Found({ words }: { words: string }) {
  const { t } = useTranslation()
  const found = useGuestSearch(words)
  if (found.error) return <Problem>{found.error.message}</Problem>
  if (found.isPending) return <Loading text={t("explore.searching")} />
  if (found.data.length === 0) return <Empty title={t("explore.noFileMatch", { words })} />
  return (
    <FileTable>
      {found.data.map((file) => (
        <FileRow key={file.catalog + file.content} file={file} />
      ))}
    </FileTable>
  )
}
