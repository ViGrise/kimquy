import { Trans, useTranslation } from "react-i18next"
import { Link } from "react-router"
import { FollowButton } from "@/components/FollowButton"
import { JoinForm } from "@/components/JoinForm"
import { PieceBar } from "@/components/PieceBar"
import {
  Empty,
  Note,
  Page,
  Panel,
  PanelTitle,
  Pill,
  Placeholder,
  Table,
  buttonClassName,
  td,
  th,
} from "@/components/ui"
import { ROUTER, catalogPath } from "@/config/router"
import { useNode, useStatuses } from "@/services/node/node.hook"
import type { Activity, Catalog, Status } from "@/services/node/node.type"
import { catalogName } from "@/utils/catalog"
import { ago, number, size } from "@/utils/format"
import { type Tone, health } from "@/utils/health"

function Metric({ name, value, note }: { name: string; value: string; note: string }) {
  return (
    <div className='flex min-w-0 flex-col bg-white px-3.5 py-2.5'>
      <dt className='text-sm text-muted'>{name}</dt>
      <dd className='flex flex-wrap items-baseline gap-x-2'>
        <strong className='font-display text-2xl leading-tight font-bold tracking-[-0.4px] tabular-nums'>
          {value}
        </strong>
        <span className='text-sm text-muted'>{note}</span>
      </dd>
    </div>
  )
}

export default function OverviewPage() {
  const { t } = useTranslation()
  const { overview, state } = useNode()
  const content = overview.catalogs.filter((c) => c.kind !== "directory" && c.kind !== "blocklist")
  const statuses = useStatuses(content)
  const held = overview.catalogs.reduce((sum, c) => sum + c.used, 0)
  const given = overview.catalogs.reduce((sum, c) => sum + c.quota, 0)
  const files = overview.catalogs.reduce((sum, c) => sum + c.filesHeld, 0)
  const known = content.flatMap((c) => statuses[c.id] ?? [])
  const below = known.reduce((sum, s) => sum + s.belowTarget, 0)
  const external = state.node.state === "running" && state.node.external

  if (overview.catalogs.length === 0) return <FirstSteps />
  return (
    <Page
      title={t("overview.title")}
      note={[
        t("overview.note", { count: content.length }),
        external ? t("overview.external") : "",
      ].join(" ")}
      actions={
        <>
          <FollowButton />
          <Link to={ROUTER.PUBLISHING} className={buttonClassName("main")}>
            {t("overview.publish")}
          </Link>
        </>
      }
    >
      <dl className='grid shrink-0 grid-cols-4 gap-px border border-line bg-line max-lg:grid-cols-2'>
        <Metric
          name={t("overview.metric.held")}
          value={size(held)}
          note={
            given > 0
              ? t("overview.metric.heldOf", { given: size(given) })
              : t("overview.metric.own")
          }
        />
        <Metric
          name={t("overview.metric.files")}
          value={number(files)}
          note={t("overview.metric.filesNote")}
        />
        <Metric
          name={t("overview.metric.proven")}
          value={number(overview.proven)}
          note={t("overview.metric.provenNote")}
        />
        <Metric
          name={t("overview.metric.below")}
          value={known.length ? number(below) : "–"}
          note={
            known.length < content.length
              ? t("overview.metric.checking")
              : t("overview.metric.belowNote")
          }
        />
      </dl>
      <div className='flex flex-wrap gap-2.5'>
        <Panel className='flex-[3_1_440px]'>
          <PanelTitle note={t("overview.health.note")}>{t("overview.health.title")}</PanelTitle>
          <div className='flex flex-col gap-3'>
            {content.map((catalog) => (
              <CatalogHealth key={catalog.id} catalog={catalog} status={statuses[catalog.id]} />
            ))}
          </div>
        </Panel>
        <Attention catalogs={content} statuses={statuses} />
      </div>
      <Panel>
        <PanelTitle>{t("overview.activity.title")}</PanelTitle>
        {overview.activity.length === 0 ? (
          <p className='text-muted'>{t("overview.activity.none")}</p>
        ) : (
          <Table minWidth={560}>
            <thead>
              <tr>
                <th scope='col' className={`${th} w-[46%]`}>
                  {t("overview.activity.event")}
                </th>
                <th scope='col' className={`${th} w-[34%]`}>
                  {t("overview.activity.catalog")}
                </th>
                <th scope='col' className={th}>
                  {t("overview.activity.when")}
                </th>
              </tr>
            </thead>
            <tbody>
              {overview.activity.slice(0, 12).map((activity, i) => (
                <ActivityRow
                  // Two events may share a time and a catalog; rows have no identity.
                  key={`${activity.time} ${i}`}
                  activity={activity}
                  catalog={overview.catalogs.find((c) => c.id === activity.catalog)}
                />
              ))}
            </tbody>
          </Table>
        )}
      </Panel>
    </Page>
  )
}

function CatalogHealth({ catalog, status }: { catalog: Catalog; status: Status | undefined }) {
  const { t } = useTranslation()
  const state = status && health(status)
  return (
    <Link to={catalogPath(catalog.id)} className='flex flex-col gap-1'>
      <span className='flex items-center justify-between gap-3'>
        <strong className='min-w-0 truncate font-semibold'>
          {catalogName(catalog, catalog.id)}
        </strong>
        <span className='flex items-center gap-3'>
          {status?.weakest && (
            <span className='text-sm whitespace-nowrap text-muted'>
              {t("overview.health.live", {
                live: status.weakest.live,
                all: status.piecesPerGroup,
              })}
            </span>
          )}
          <Pill tone={state?.tone ?? "quiet"}>
            {state
              ? t(`common.health.${state.state}`, { count: state.missing })
              : t("common.health.checking")}
          </Pill>
        </span>
      </span>
      {status && state ? (
        <PieceBar status={status} tone={state.tone} />
      ) : (
        <Placeholder className='h-2.5 w-full' />
      )}
    </Link>
  )
}

function Attention({
  catalogs,
  statuses,
}: {
  catalogs: Catalog[]
  statuses: Record<string, Status | undefined>
}) {
  const { t } = useTranslation()
  const notes = catalogs.flatMap((catalog) => {
    const status = statuses[catalog.id]
    if (!status?.weakest) return []
    const { weakest, piecesPerGroup } = status
    const { tone, missing } = health(status)
    if (tone === "good" || tone === "quiet") return []
    const name = catalogName(catalog, catalog.id)
    const lost = weakest.live < weakest.needed
    const title = lost
      ? t("overview.attention.lostTitle", { name, count: status.needsSource })
      : missing > 0
        ? t("overview.attention.holdersTitle", {
            name,
            holders: piecesPerGroup - missing,
            all: piecesPerGroup,
          })
        : t("overview.attention.rebuildingTitle", { name, count: status.belowTarget })
    const text = lost
      ? t("overview.attention.lostText")
      : missing > 0
        ? catalog.published
          ? t("overview.attention.shareText")
          : t("overview.attention.holdersText", { needed: weakest.needed })
        : t("overview.attention.rebuildingText")
    return [{ id: catalog.id, tone: tone as "warn" | "bad", title, text, act: lost || missing > 0 }]
  })
  return (
    <Panel className='flex-[2_1_320px]'>
      <PanelTitle>{t("overview.attention.title")}</PanelTitle>
      <div className='flex flex-col gap-2'>
        {notes.length === 0 && <p className='text-muted'>{t("overview.attention.none")}</p>}
        {notes.map((note) => (
          <Note key={note.id} tone={note.tone} title={note.title}>
            <p>{note.text}</p>
            {note.act && (
              <div>
                <Link to={catalogPath(note.id)} className={buttonClassName()}>
                  {t("overview.attention.open")}
                </Link>
              </div>
            )}
          </Note>
        ))}
      </div>
    </Panel>
  )
}

const TONES: Record<Activity["event"], Tone> = {
  fetched: "good",
  rebuilt: "good",
  released: "quiet",
  published: "good",
  holdersLost: "bad",
  trouble: "warn",
  recovered: "good",
}

const DOTS: Record<Tone, string> = {
  good: "bg-forest-500",
  warn: "bg-warn",
  bad: "bg-bad",
  quiet: "bg-muted",
}

function ActivityRow({ activity, catalog }: { activity: Activity; catalog: Catalog | undefined }) {
  const { t } = useTranslation()
  const tone = TONES[activity.event]
  const text =
    activity.event === "trouble" && activity.text
      ? activity.text
      : t(`overview.activity.${activity.event}`, { count: activity.count ?? 0 })
  return (
    <tr>
      <th scope='row' className={`${td} text-left font-semibold`}>
        <span className='flex items-baseline gap-2.5'>
          <span className={`size-2 shrink-0 ${DOTS[tone]}`} />
          <span className='wrap-anywhere'>{text}</span>
        </span>
      </th>
      <td className={td}>{catalogName(catalog, activity.catalog)}</td>
      <td className={`${td} whitespace-nowrap text-muted`}>{ago(activity.time)}</td>
    </tr>
  )
}

function FirstSteps() {
  const { t } = useTranslation()
  const { overview } = useNode()
  return (
    <Page title={t("overview.first.title")} note={t("overview.first.note")}>
      <div className='flex flex-wrap items-start gap-2.5'>
        <Panel className='flex-[1_1_380px]'>
          <PanelTitle note={t("overview.first.joinNote")}>
            {overview.contacts > 0 ? t("overview.first.onNetwork") : t("overview.first.join")}
          </PanelTitle>
          {overview.contacts > 0 ? (
            <p>
              <Trans
                i18nKey='overview.first.contacts'
                count={overview.contacts}
                components={{
                  link: (
                    <Link to={ROUTER.NETWORK} className='font-semibold text-forest-600 underline' />
                  ),
                }}
              />
            </p>
          ) : (
            <JoinForm />
          )}
        </Panel>
        <Panel className='flex-[1_1_380px]'>
          <Empty title={t("overview.first.followTitle")}>
            <p className='text-muted'>{t("overview.first.followText")}</p>
            <div className='flex flex-wrap gap-2'>
              <FollowButton look='main' />
              <Link to={ROUTER.PUBLISHING} className={buttonClassName()}>
                {t("overview.first.create")}
              </Link>
            </div>
          </Empty>
        </Panel>
      </div>
    </Page>
  )
}
