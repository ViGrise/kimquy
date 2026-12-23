import { useState } from "react"
import { useTranslation } from "react-i18next"
import { useSearchParams } from "react-router"
import { CATALOG_ICON, CatalogLabel } from "@/components/CatalogLabel"
import { FileLabel } from "@/components/FileLabel"
import { SharingButton } from "@/components/SharingButton"
import {
  Button,
  type Column,
  DataTable,
  Empty,
  type Grouping,
  Loading,
  Page,
  Pill,
  Problem,
  Segmented,
} from "@/components/ui"
import { useNode } from "@/services/node/node.hook"
import { KINDS } from "@/services/transfers/transfers.constant"
import { useTransfers } from "@/services/transfers/transfers.hook"
import { type FileTransfer, type TransferKind, kindOf } from "@/services/transfers/transfers.type"
import { useLayoutStore } from "@/stores/useLayoutStore"
import { catalogName } from "@/utils/catalog"
import { percent, rate, size, wait } from "@/utils/format"
import { Details } from "./components/Details"

const TONES = {
  downloading: "good",
  healing: "warn",
  serving: "neutral",
  seeding: "neutral",
} as const

const keyOf = (transfer: FileTransfer) => `${transfer.flow} ${transfer.content}`

const sum = (transfers: FileTransfer[], of: "down" | "up") =>
  transfers.reduce((total, transfer) => total + transfer[of], 0)

const share = ({ groups }: FileTransfer) =>
  groups && groups.all > 0 ? groups.done / groups.all : null

export default function TransfersPage() {
  const { t } = useTranslation()
  const { overview } = useNode()
  const [search, setSearch] = useSearchParams()
  const peer = search.get("with") ?? undefined
  const transfers = useTransfers({ live: true, peer })
  const { groupTransfers, change } = useLayoutStore()
  const [kind, setKind] = useState<TransferKind | "all">("all")
  const [typed, setTyped] = useState("")
  const [chosen, setChosen] = useState<string>()

  const all = transfers.data ?? []
  const nameOf = (id: string | null) =>
    id
      ? catalogName(
          overview.catalogs.find((c) => c.id === id),
          id,
        )
      : t("transfers.unlisted")
  const labelOf = (id: string | null, size?: number) =>
    id ? <CatalogLabel size={size}>{nameOf(id)}</CatalogLabel> : nameOf(id)
  const fileOf = ({ path, content }: FileTransfer) => path ?? content.slice(0, 12)
  const words = typed.trim().toLowerCase()
  const shown = all.filter(
    (transfer) =>
      (kind === "all" || kindOf(transfer) === kind) &&
      (!words || `${fileOf(transfer)} ${nameOf(transfer.catalog)}`.toLowerCase().includes(words)),
  )
  const count = (wanted: TransferKind) => all.filter((one) => kindOf(one) === wanted).length

  const columns: Column<FileTransfer>[] = [
    {
      id: "file",
      name: t("transfers.column.file"),
      value: fileOf,
      cell: (transfer) => (
        <FileLabel path={fileOf(transfer)}>
          {fileOf(transfer)}
          {!groupTransfers && (
            <span className='block text-sm font-normal text-muted'>
              {labelOf(transfer.catalog, 13)}
            </span>
          )}
        </FileLabel>
      ),
      className: "w-[32%]",
    },
    {
      id: "status",
      name: t("transfers.column.status"),
      value: (transfer) => KINDS.indexOf(kindOf(transfer)),
      cell: (transfer) => (
        <Pill tone={TONES[kindOf(transfer)]}>{t(`transfers.kind.${kindOf(transfer)}`)}</Pill>
      ),
    },
    {
      id: "catalog",
      name: t("transfers.column.catalog"),
      hidden: true,
      value: (transfer) => nameOf(transfer.catalog),
      cell: (transfer) => labelOf(transfer.catalog),
    },
    {
      id: "size",
      name: t("transfers.column.size"),
      number: true,
      value: (transfer) => transfer.size,
      cell: (transfer) => (transfer.size === null ? "–" : size(transfer.size)),
    },
    {
      id: "progress",
      name: t("transfers.column.progress"),
      number: true,
      value: share,
      cell: (transfer) => <Progress share={share(transfer)} />,
    },
    {
      id: "down",
      name: t("transfers.column.down"),
      number: true,
      value: (transfer) => transfer.down,
      cell: (transfer) => rate(transfer.down),
    },
    {
      id: "up",
      name: t("transfers.column.up"),
      number: true,
      value: (transfer) => transfer.up,
      cell: (transfer) => rate(transfer.up),
    },
    {
      id: "received",
      name: t("transfers.column.received"),
      number: true,
      hidden: true,
      value: (transfer) => transfer.received,
      cell: (transfer) => size(transfer.received),
    },
    {
      id: "sent",
      name: t("transfers.column.sent"),
      number: true,
      hidden: true,
      value: (transfer) => transfer.sent,
      cell: (transfer) => size(transfer.sent),
    },
    {
      id: "peers",
      name: t("transfers.column.peers"),
      number: true,
      value: (transfer) => transfer.peers,
      cell: (transfer) => transfer.peers,
    },
    {
      id: "left",
      name: t("transfers.column.left"),
      number: true,
      value: (transfer) => transfer.left,
      cell: (transfer) => (transfer.left === null ? "–" : wait(transfer.left)),
    },
    {
      id: "sources",
      name: t("transfers.column.sources"),
      hidden: true,
      value: (transfer) => transfer.sources.join(", "),
      cell: (transfer) => transfer.sources.join(", ") || "–",
    },
  ]
  const byCatalog: Grouping<FileTransfer> = {
    of: (transfer) => transfer.catalog ?? "",
    name: (id) => nameOf(id || null),
    icon: (id) => (id ? CATALOG_ICON : undefined),
    cell: (column, members) =>
      column === "down" || column === "up" ? rate(sum(members, column)) : null,
  }

  return (
    <Page
      fill
      title={t("transfers.title")}
      note={
        <>
          {t("transfers.note")}{" "}
          <span className='tabular-nums'>
            {t("transfers.rates", { down: rate(sum(all, "down")), up: rate(sum(all, "up")) })}
          </span>
        </>
      }
      actions={<SharingButton />}
    >
      <div className='flex flex-wrap items-center gap-1.5'>
        <Segmented
          label={t("transfers.show")}
          value={kind}
          options={[
            ["all", `${t("transfers.all")} ${all.length}`],
            ...KINDS.map((one): [TransferKind, string] => [
              one,
              `${t(`transfers.kind.${one}`)} ${count(one)}`,
            ]),
          ]}
          change={setKind}
        />
        <input
          type='search'
          aria-label={t("transfers.filter")}
          placeholder={t("transfers.filter")}
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
          className='min-h-control min-w-0 flex-[1_1_200px] border border-line-strong bg-surface px-2.5'
        />
        <Button
          aria-pressed={groupTransfers}
          className={groupTransfers ? "border-accent-strong bg-tint" : undefined}
          onClick={() => change({ groupTransfers: !groupTransfers })}
        >
          {t("transfers.group")}
        </Button>
      </div>
      {peer && (
        <p className='flex flex-wrap items-center gap-2 text-sm'>
          <span className='wrap-anywhere'>{t("transfers.with", { peer: peer.slice(0, 40) })}</span>
          <Button onClick={() => setSearch({})}>{t("transfers.everyone")}</Button>
        </p>
      )}
      <div className='flex min-h-0 flex-1 flex-col border border-line bg-surface'>
        {transfers.error ? (
          <div className='p-panel'>
            <Problem>{transfers.error.message}</Problem>
          </div>
        ) : !transfers.data ? (
          <div className='p-panel'>
            <Loading text={t("transfers.title")} />
          </div>
        ) : shown.length === 0 ? (
          <div className='p-panel'>
            <Empty title={all.length === 0 ? t("transfers.none") : t("transfers.noMatch")}>
              {all.length === 0 && <p className='text-muted'>{t("transfers.noneText")}</p>}
            </Empty>
          </div>
        ) : (
          <DataTable
            fill
            id='transfers'
            label={t("transfers.title")}
            columns={columns}
            rows={shown}
            rowKey={keyOf}
            sort={{ column: "status", down: false }}
            minWidth={880}
            group={groupTransfers ? byCatalog : undefined}
            selected={chosen}
            select={(transfer) => setChosen(keyOf(transfer))}
          />
        )}
      </div>
      <Details chosen={chosen} transfer={all.find((one) => keyOf(one) === chosen)} />
    </Page>
  )
}

function Progress({ share }: { share: number | null }) {
  if (share === null) return "–"
  return (
    <span className='inline-flex items-center gap-2'>
      <span className='block h-2 w-20 bg-empty'>
        <span className='block h-full bg-forest-500' style={{ width: `${share * 100}%` }} />
      </span>
      {percent(share)}
    </span>
  )
}
