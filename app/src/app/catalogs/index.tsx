import { useState } from "react"
import { useTranslation } from "react-i18next"
import { Link } from "react-router"
import { CatalogLabel } from "@/components/CatalogLabel"
import { FollowButton } from "@/components/FollowButton"
import { CreateCatalogButton } from "@/components/PublishButtons"
import { type Column, DataTable, Empty, Page, Panel, Pill, Segmented } from "@/components/ui"
import { catalogPath } from "@/config/router"
import { useNode, useStatuses } from "@/services/node/node.hook"
import type { Catalog, Status } from "@/services/node/node.type"
import { catalogName } from "@/utils/catalog"
import { number, size } from "@/utils/format"
import { type Tone, health } from "@/utils/health"

/** Colors that tell catalogs apart, also in lightness. */
const COLORS = Array.from({ length: 8 }, (_, i) => `var(--series-${i + 1})`)

/** The worst health first. */
const TONE_ORDER: Tone[] = ["bad", "warn", "quiet", "good"]

const roleOf = (catalog: Catalog) =>
  catalog.kind === "directory" || catalog.kind === "blocklist"
    ? catalog.kind
    : catalog.published
      ? "publisher"
      : catalog.kind
        ? "follower"
        : "waiting"

type Shown = "all" | "own" | "followed"
const SHOWN: Shown[] = ["all", "own", "followed"]
const isShown: Record<Shown, (catalog: Catalog) => boolean> = {
  all: () => true,
  own: (catalog) => catalog.published,
  followed: (catalog) => catalog.followed,
}

interface Row {
  catalog: Catalog
  name: string
  color: string
  status: Status | undefined
}

export default function CatalogsPage() {
  const { t } = useTranslation()
  const { overview, state } = useNode()
  const [shown, setShown] = useState<Shown>("all")
  const statuses = useStatuses(overview.catalogs.filter((c) => c.kind === "content"))
  const catalogs = [...overview.catalogs].sort((a, b) => b.used - a.used)
  const used = catalogs.reduce((sum, c) => sum + c.used, 0)
  const own = catalogs.filter((c) => c.published).reduce((sum, c) => sum + c.used, 0)
  const given = catalogs.reduce((sum, c) => sum + c.quota, 0)
  // Published files take space beside what is given.
  const all = Math.max(used, given + own, 1)
  const free = Math.max(0, given - (used - own))
  const rows = catalogs.map((catalog, i): Row => ({
    catalog,
    name: catalogName(catalog, catalog.id),
    color: COLORS[i % COLORS.length] ?? "",
    status: statuses[catalog.id],
  }))
  const columns: Column<Row>[] = [
    {
      id: "name",
      name: t("catalogs.column.catalog"),
      value: (row) => row.name,
      cell: ({ catalog, name, color }) => (
        <span className='flex items-center gap-2'>
          <span className='size-2.5 shrink-0' style={{ background: color }} />
          <span className='flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1'>
            <CatalogLabel>
              <Link to={catalogPath(catalog.id)} className='hover:text-accent'>
                {name}
              </Link>
            </CatalogLabel>
            {catalog.waiting > 0 && (
              <Pill tone='warn'>{t("catalogs.waiting", { count: catalog.waiting })}</Pill>
            )}
          </span>
        </span>
      ),
      className: "w-[32%]",
    },
    {
      id: "role",
      name: t("catalogs.column.role"),
      value: ({ catalog }) => t(`catalogs.role.${roleOf(catalog)}`),
      cell: ({ catalog }) => t(`catalogs.role.${roleOf(catalog)}`),
      className: "whitespace-nowrap",
    },
    {
      id: "health",
      name: t("catalogs.column.health"),
      value: ({ status }) => status && TONE_ORDER.indexOf(health(status).tone),
      cell: ({ catalog, status }) => <HealthPill catalog={catalog} status={status} />,
    },
    {
      id: "live",
      name: t("catalogs.column.live"),
      number: true,
      value: ({ status }) => status?.weakest?.live,
      cell: ({ status }) =>
        status?.weakest
          ? t("catalogs.live", { live: status.weakest.live, all: status.piecesPerGroup })
          : "–",
    },
    {
      id: "holders",
      name: t("catalogs.column.holders"),
      number: true,
      hidden: true,
      value: ({ status }) => status?.holders.length,
      cell: ({ status }) => (status ? number(status.holders.length) : "–"),
    },
    {
      id: "entries",
      name: t("catalogs.column.entries"),
      number: true,
      value: ({ catalog }) => catalog.entries,
      cell: ({ catalog }) => number(catalog.entries),
    },
    {
      id: "held",
      name: t("catalogs.column.held"),
      number: true,
      value: ({ catalog }) => catalog.used,
      cell: ({ catalog }) => size(catalog.used),
    },
    {
      id: "given",
      name: t("catalogs.column.given"),
      number: true,
      value: ({ catalog }) => catalog.quota,
      cell: ({ catalog }) =>
        catalog.published && !catalog.followed ? t("catalogs.ownFiles") : size(catalog.quota),
    },
  ]
  return (
    <Page
      title={t("catalogs.title")}
      note={t("catalogs.note", { store: state.store })}
      actions={
        <>
          <CreateCatalogButton />
          <FollowButton look='main' />
        </>
      }
    >
      <Panel>
        {catalogs.length === 0 ? (
          <Empty title={t("catalogs.empty")}>
            <p className='max-w-prose text-muted'>{t("publishing.first.text")}</p>
          </Empty>
        ) : (
          <>
            <div className='mb-2 flex flex-wrap items-baseline justify-between gap-x-5 gap-y-1'>
              <h2 className='font-display text-xl font-bold tracking-[-0.3px]'>
                {t("catalogs.held", { used: size(used) })}
              </h2>
              {given > 0 && (
                <span className='text-muted'>
                  {t("catalogs.free", { free: size(free), given: size(given) })}
                </span>
              )}
            </div>
            <div
              role='img'
              aria-label={t("catalogs.bar", { used: size(used), count: catalogs.length })}
              className='mb-2 flex h-4 gap-px overflow-hidden bg-empty'
            >
              {rows.map(({ catalog, color }) => (
                <span
                  key={catalog.id}
                  style={{ width: `${(catalog.used / all) * 100}%`, background: color }}
                />
              ))}
            </div>
            {/* A choice between two kinds needs both. */}
            {SHOWN.every((kind) => catalogs.some(isShown[kind])) && (
              <div className='mb-2'>
                <Segmented
                  label={t("catalogs.show.label")}
                  value={shown}
                  options={SHOWN.map((kind) => [kind, t(`catalogs.show.${kind}`)])}
                  change={setShown}
                />
              </div>
            )}
            <DataTable
              id='catalogs'
              columns={columns}
              rows={rows.filter((row) => isShown[shown](row.catalog))}
              rowKey={(row) => row.catalog.id}
              minWidth={780}
            />
          </>
        )}
      </Panel>
    </Page>
  )
}

function HealthPill({ catalog, status }: { catalog: Catalog; status: Status | undefined }) {
  const { t } = useTranslation()
  if (catalog.kind !== "content") return "–"
  if (!status) return <Pill tone='quiet'>{t("common.health.checking")}</Pill>
  const { tone, state, missing } = health(status)
  return <Pill tone={tone}>{t(`common.health.${state}`, { count: missing })}</Pill>
}
