import { type FormEvent, useState } from "react"
import { useTranslation } from "react-i18next"
import { Link } from "react-router"
import { FileActions } from "@/components/FileActions"
import { FollowButton } from "@/components/FollowButton"
import {
  Button,
  Empty,
  Icon,
  Loading,
  Page,
  Panel,
  Pill,
  Problem,
  Segmented,
  Table,
  td,
  th,
} from "@/components/ui"
import { catalogPath } from "@/config/router"
import { useListed } from "@/services/catalogs/catalogs.hook"
import { useNode } from "@/services/node/node.hook"
import { useSearch } from "@/services/search/search.hook"
import { catalogName } from "@/utils/catalog"
import { license, number, size } from "@/utils/format"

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

interface Row {
  id: string
  name: string
  about: string
  entries?: number
  followed: boolean
}

function Catalogs({ words }: { words: string }) {
  const { t } = useTranslation()
  const { overview } = useNode()
  const listed = useListed()
  const own: Row[] = overview.catalogs.map((c) => ({
    id: c.id,
    name: catalogName(c, c.id),
    about: c.published
      ? t("explore.about.published")
      : c.kind === "directory"
        ? t("explore.about.directory")
        : c.kind === "blocklist"
          ? t("explore.about.blocklist")
          : c.name
            ? ""
            : t("explore.about.waiting"),
    entries: c.name ? c.entries : undefined,
    followed: true,
  }))
  const known = new Set(own.map((c) => c.id))
  const others: Row[] = (listed.data ?? [])
    .filter((c) => !known.has(c.id))
    .map((c) => ({
      id: c.id,
      name: c.name,
      about: c.description ?? t("explore.about.listedBy", { directory: c.directory }),
      followed: false,
    }))
  const wanted = words.toLowerCase()
  const rows = [...own, ...others].filter(
    (row) => !wanted || `${row.name} ${row.about}`.toLowerCase().includes(wanted),
  )
  if (rows.length === 0) {
    if (listed.isPending) return <Loading text={t("explore.loadingCatalogs")} />
    return (
      <Empty title={words ? t("explore.noCatalogMatch") : t("explore.noCatalogs")}>
        <p className='text-muted'>
          {words ? t("explore.noCatalogMatchText") : t("explore.noCatalogsText")}
        </p>
      </Empty>
    )
  }
  return (
    <Table minWidth={620}>
      <thead>
        <tr>
          <th scope='col' className={`${th} w-[60%]`}>
            {t("explore.column.catalog")}
          </th>
          <th scope='col' className={`${th} text-right`}>
            {t("explore.column.entries")}
          </th>
          <th scope='col' className={`${th} text-right`}>
            {t("explore.column.follow")}
          </th>
        </tr>
      </thead>
      <tbody>
        {rows.map((row) => (
          <tr key={row.id}>
            <th scope='row' className={`${td} text-left`}>
              {row.followed ? (
                <Link to={catalogPath(row.id)} className='font-semibold underline'>
                  {row.name}
                </Link>
              ) : (
                <span className='font-semibold'>{row.name}</span>
              )}
              <span className='block text-sm font-normal text-muted'>{row.about}</span>
            </th>
            <td className={`${td} text-right tabular-nums`}>
              {row.entries === undefined ? "–" : number(row.entries)}
            </td>
            <td className={`${td} text-right`}>
              {row.followed ? (
                <Pill tone='good'>{t("explore.following")}</Pill>
              ) : (
                <FollowButton catalog={row} text={t("common.follow.submit")} />
              )}
            </td>
          </tr>
        ))}
      </tbody>
    </Table>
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
  return (
    <div
      className={found.isPlaceholderData ? "opacity-60" : undefined}
      aria-busy={found.isFetching}
    >
      <p className='mb-2 text-sm text-muted'>{t("explore.found", { count: hits.length })}</p>
      <Table minWidth={720}>
        <thead>
          <tr>
            <th scope='col' className={`${th} w-[44%]`}>
              {t("explore.column.file")}
            </th>
            <th scope='col' className={th}>
              {t("explore.column.license")}
            </th>
            <th scope='col' className={`${th} text-right`}>
              {t("explore.column.size")}
            </th>
            <th scope='col' className={`${th} text-right`}>
              {t("explore.column.read")}
            </th>
          </tr>
        </thead>
        <tbody>
          {hits.map((hit) => (
            <tr key={`${hit.catalog} ${hit.content}`}>
              <th scope='row' className={`${td} text-left`}>
                <span className='font-semibold wrap-anywhere'>{hit.title}</span>
                <Link
                  to={catalogPath(hit.catalog)}
                  className='block text-sm font-normal text-muted hover:underline'
                >
                  {catalogName(
                    overview.catalogs.find((c) => c.id === hit.catalog),
                    hit.catalog,
                  )}
                </Link>
              </th>
              <td className={td}>{license(hit.license)}</td>
              <td className={`${td} text-right whitespace-nowrap tabular-nums`}>
                {size(hit.size)}
              </td>
              <td className={`${td} text-right`}>
                <FileActions content={hit.content} path={hit.path} />
              </td>
            </tr>
          ))}
        </tbody>
      </Table>
    </div>
  )
}
