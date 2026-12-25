import { type FormEvent, useState } from "react"
import { useTranslation } from "react-i18next"
import { Link } from "react-router"
import { CatalogLabel } from "@/components/CatalogLabel"
import { FileActions } from "@/components/FileActions"
import { FileLabel } from "@/components/FileLabel"
import { FollowButton } from "@/components/FollowButton"
import {
  Button,
  type Column,
  DataTable,
  Empty,
  Icon,
  Loading,
  Page,
  Panel,
  Problem,
  Segmented,
} from "@/components/ui"
import { catalogPath } from "@/config/router"
import { useListed } from "@/services/catalogs/catalogs.hook"
import type { ListedCatalog } from "@/services/catalogs/catalogs.type"
import { useNode } from "@/services/node/node.hook"
import { useSearch } from "@/services/search/search.hook"
import type { FileHit } from "@/services/search/search.type"
import { catalogName } from "@/utils/catalog"
import { license, size } from "@/utils/format"

type Kind = "catalogs" | "files"

export default function ExplorePage() {
  const { t } = useTranslation()
  const [kind, setKind] = useState<Kind>("catalogs")
  const [typed, setTyped] = useState("")
  const [words, setWords] = useState("")
  const submit = (event: FormEvent) => {
    event.preventDefault()
    setWords(typed.trim())
    if (typed.trim()) setKind("files")
  }
  return (
    <Page
      title={t("explore.title")}
      note={t("explore.note")}
      actions={<FollowButton text={t("explore.followById")} />}
    >
      <Panel>
        <form onSubmit={submit} className='mb-2.5 flex flex-wrap items-center gap-1.5'>
          <label className='flex min-h-control flex-[1_1_300px] items-center gap-2 field border border-line-strong px-2.5 text-muted'>
            <Icon name='search' />
            <span className='sr-only'>{t("explore.search")}</span>
            <input
              type='search'
              value={typed}
              onChange={(e) => {
                setTyped(e.target.value)
                if (!e.target.value) setWords("")
              }}
              placeholder={t("explore.searchPlaceholder")}
              className='in-field min-w-0 flex-1 appearance-none bg-transparent text-base text-ink placeholder:text-muted'
            />
          </label>
          <Button type='submit' look='main'>
            {t("explore.search")}
          </Button>
          <Segmented
            label={t("explore.show")}
            value={kind}
            options={[
              ["catalogs", t("explore.catalogs")],
              ["files", t("explore.files")],
            ]}
            change={setKind}
          />
        </form>
        {kind === "catalogs" ? <Catalogs words={words} /> : <Files words={words} />}
      </Panel>
    </Page>
  )
}

function Catalogs({ words }: { words: string }) {
  const { t } = useTranslation()
  const { overview } = useNode()
  const listed = useListed()
  const known = new Set(overview.catalogs.map((c) => c.id))
  const wanted = words.toLowerCase()
  const rows = (listed.data ?? []).filter(
    (c) =>
      !known.has(c.id) &&
      (!wanted || `${c.name} ${c.description ?? ""}`.toLowerCase().includes(wanted)),
  )
  if (listed.error) return <Problem>{listed.error.message}</Problem>
  if (listed.isPending) return <Loading text={t("explore.loadingCatalogs")} />
  if (rows.length === 0) {
    return (
      <Empty title={words ? t("explore.noCatalogMatch") : t("explore.noCatalogs")}>
        <p className='text-muted'>
          {words ? t("explore.noCatalogMatchText") : t("explore.noCatalogsText")}
        </p>
      </Empty>
    )
  }
  const columns: Column<ListedCatalog>[] = [
    {
      id: "name",
      name: t("explore.column.catalog"),
      value: (c) => c.name,
      cell: (c) => (
        <CatalogLabel>
          {c.name}
          {c.description && (
            <span className='block text-sm font-normal text-muted'>{c.description}</span>
          )}
        </CatalogLabel>
      ),
      className: "w-[56%]",
    },
    {
      id: "directory",
      name: t("explore.column.directory"),
      value: (c) => c.directory,
      cell: (c) => <CatalogLabel>{c.directory}</CatalogLabel>,
    },
    {
      id: "follow",
      name: t("explore.column.follow"),
      number: true,
      cell: (c) => <FollowButton catalog={c} text={t("common.follow.submit")} />,
    },
  ]
  return (
    <DataTable
      id='listed'
      columns={columns}
      rows={rows}
      rowKey={(c) => c.id}
      sort={{ column: "name", down: false }}
      minWidth={560}
    />
  )
}

function Files({ words }: { words: string }) {
  const { t } = useTranslation()
  const { overview } = useNode()
  const found = useSearch(words)
  if (!words) {
    return (
      <Empty title={t("explore.ask")}>
        <p className='text-muted'>{t("explore.askText")}</p>
      </Empty>
    )
  }
  if (found.error) return <Problem>{found.error.message}</Problem>
  if (!found.data) return <Loading text={t("explore.searching")} />
  const hits = found.data.filter((hit) => hit.kind === "file")
  if (hits.length === 0) {
    return (
      <Empty title={t("explore.noFileMatch", { words })}>
        <p className='text-muted'>{t("explore.noFileMatchText")}</p>
      </Empty>
    )
  }
  const nameOf = (id: string) =>
    catalogName(
      overview.catalogs.find((c) => c.id === id),
      id,
    )
  const columns: Column<FileHit>[] = [
    {
      id: "file",
      name: t("explore.column.file"),
      value: (hit) => hit.title,
      cell: (hit) => <FileLabel path={hit.path}>{hit.title}</FileLabel>,
      className: "w-[40%]",
    },
    {
      id: "catalog",
      name: t("explore.column.catalog"),
      value: (hit) => nameOf(hit.catalog),
      cell: (hit) => (
        <CatalogLabel>
          <Link to={catalogPath(hit.catalog)} className='hover:text-accent'>
            {nameOf(hit.catalog)}
          </Link>
        </CatalogLabel>
      ),
    },
    {
      id: "license",
      name: t("explore.column.license"),
      value: (hit) => license(hit.license),
      cell: (hit) => license(hit.license),
    },
    {
      id: "size",
      name: t("explore.column.size"),
      number: true,
      value: (hit) => hit.size,
      cell: (hit) => size(hit.size),
    },
    {
      id: "read",
      name: t("explore.column.read"),
      number: true,
      cell: (hit) => <FileActions content={hit.content} path={hit.path} size={hit.size} />,
    },
  ]
  return (
    <div
      className={found.isPlaceholderData ? "opacity-60" : undefined}
      aria-busy={found.isFetching}
    >
      <p className='mb-2 text-sm text-muted'>{t("explore.found", { count: hits.length })}</p>
      <DataTable
        id='found'
        columns={columns}
        rows={hits}
        rowKey={(hit) => `${hit.catalog} ${hit.content}`}
        minWidth={720}
      />
    </div>
  )
}
