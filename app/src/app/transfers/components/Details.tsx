import { twMerge } from "tailwind-merge"
import { type ReactNode, useId, useState } from "react"
import { useTranslation } from "react-i18next"
import { Link } from "react-router"
import { CatalogLabel } from "@/components/CatalogLabel"
import { FileLabel } from "@/components/FileLabel"
import { NodeName } from "@/components/NodeName"
import { PeerAddress, addressText } from "@/components/PeerAddress"
import { type Column, DataTable, Dock, Loading, Pill, Problem } from "@/components/ui"
import { catalogPath } from "@/config/router"
import { useNode, useNodeNames } from "@/services/node/node.hook"
import { useTransfer } from "@/services/transfers/transfers.hook"
import {
  type FileTransfer,
  type TransferDetails,
  type TransferPeer,
  kindOf,
} from "@/services/transfers/transfers.type"
import { useLayoutStore } from "@/stores/useLayoutStore"
import { catalogName } from "@/utils/catalog"
import { number, percent, rate, size, wait } from "@/utils/format"

const TABS = ["general", "peers", "pieces", "sources"] as const
type Tab = (typeof TABS)[number]

/** What is known of the transfer that is chosen, fixed below the list. */
export function Details({
  chosen,
  transfer,
}: {
  chosen: string | undefined
  transfer: FileTransfer | undefined
}) {
  const { t } = useTranslation()
  const { detailsHeight, detailsFolded, change } = useLayoutStore()
  const [tab, setTab] = useState<Tab>("peers")
  const found = useTransfer(transfer)
  const id = useId()
  const open = (wanted: Tab) => {
    change({ detailsFolded: wanted === tab && !detailsFolded })
    setTab(wanted)
  }
  let content: ReactNode
  if (!chosen) content = <Hint>{t("transfers.details.choose")}</Hint>
  else if (!transfer || found.data === null) content = <Hint>{t("transfers.details.ended")}</Hint>
  else if (found.error) content = <Problem>{found.error.message}</Problem>
  else if (!found.data) content = <Loading text={t("transfers.details.label")} />
  else if (tab === "general") content = <General transfer={found.data.transfer} />
  else if (tab === "peers") content = <Peers details={found.data} />
  else if (tab === "pieces") content = <Pieces details={found.data} />
  else content = <Sources transfer={found.data.transfer} />
  return (
    <Dock
      label={t("transfers.details.label")}
      height={detailsHeight}
      resize={(height) => change({ detailsHeight: height })}
      folded={detailsFolded}
    >
      <div role='tablist' className='flex shrink-0 overflow-x-auto border-b border-line px-2'>
        {TABS.map((one) => (
          <button
            key={one}
            id={`${id}-${one}`}
            type='button'
            role='tab'
            aria-selected={one === tab}
            aria-expanded={one === tab && !detailsFolded}
            aria-controls={`${id}-panel`}
            onClick={() => open(one)}
            className={twMerge(
              "-mb-px min-h-9 border-b-2 border-transparent px-3 text-sm font-semibold text-muted hover:text-ink",
              one === tab && !detailsFolded && "border-accent text-ink",
            )}
          >
            {t(`transfers.details.tabs.${one}`)}
          </button>
        ))}
      </div>
      {!detailsFolded && (
        <div
          id={`${id}-panel`}
          role='tabpanel'
          aria-labelledby={`${id}-${tab}`}
          className='min-h-0 flex-1 overflow-y-auto px-page py-2.5'
        >
          {content}
        </div>
      )}
    </Dock>
  )
}

const Hint = ({ children }: { children: ReactNode }) => <p className='text-muted'>{children}</p>

function General({ transfer }: { transfer: FileTransfer }) {
  const { t } = useTranslation()
  const { overview } = useNode()
  const { catalog, groups } = transfer
  const facts: [name: string, value: ReactNode][] = [
    [
      t("transfers.column.file"),
      <FileLabel key='file' path={transfer.path ?? ""}>
        {transfer.path ?? t("transfers.unlisted")}
      </FileLabel>,
    ],
    [
      t("transfers.column.catalog"),
      catalog && (
        <CatalogLabel>
          <Link to={catalogPath(catalog)} className='font-semibold hover:text-accent'>
            {catalogName(
              overview.catalogs.find((c) => c.id === catalog),
              catalog,
            )}
          </Link>
        </CatalogLabel>
      ),
    ],
    [t("transfers.column.status"), t(`transfers.kind.${kindOf(transfer)}`)],
    [t("transfers.column.size"), transfer.size === null ? null : size(transfer.size)],
    [t("transfers.column.received"), size(transfer.received)],
    [t("transfers.column.sent"), size(transfer.sent)],
    [
      t("transfers.details.groups"),
      groups &&
        t("transfers.details.groupsDone", { done: number(groups.done), all: number(groups.all) }),
    ],
    [t("transfers.column.left"), transfer.left === null ? null : wait(transfer.left)],
    [t("transfers.details.content"), <code key='id'>{transfer.content}</code>],
  ]
  return (
    <dl className='grid grid-cols-[max-content_minmax(0,1fr)] gap-x-6 gap-y-1'>
      {facts.map(([name, value]) => (
        <div key={name} className='contents'>
          <dt className='text-muted'>{name}</dt>
          <dd className='wrap-anywhere'>{value ?? "–"}</dd>
        </div>
      ))}
    </dl>
  )
}

function Peers({ details }: { details: TransferDetails }) {
  const { t } = useTranslation()
  const names = useNodeNames()
  if (details.peers.length === 0) return <Hint>{t("transfers.details.noPeers")}</Hint>
  const typeOf = (peer: TransferPeer) =>
    peer.publicKey === null
      ? "bittorrent"
      : details.transfer.flow === "serving"
        ? "reader"
        : "holder"
  const columns: Column<TransferPeer>[] = [
    {
      id: "address",
      name: t("catalog.holders.address"),
      value: (peer) => addressText(peer.route),
      cell: (peer) => <PeerAddress route={peer.route} country={peer.country} />,
      className: "w-[36%]",
    },
    {
      id: "node",
      name: t("transfers.details.node"),
      value: (peer) => peer.publicKey && (names[peer.publicKey] ?? peer.publicKey),
      cell: (peer) => (peer.publicKey ? <NodeName publicKey={peer.publicKey} /> : "–"),
    },
    {
      id: "type",
      name: t("transfers.details.type"),
      value: typeOf,
      cell: (peer) => (
        <Pill tone={typeOf(peer) === "holder" ? "good" : "neutral"}>
          {t(`transfers.details.${typeOf(peer)}`)}
        </Pill>
      ),
    },
    {
      id: "client",
      name: t("transfers.details.client"),
      hidden: true,
      value: (peer) => peer.client,
      cell: (peer) => peer.client ?? "–",
    },
    {
      id: "down",
      name: t("transfers.column.down"),
      number: true,
      value: (peer) => peer.down,
      cell: (peer) => rate(peer.down),
    },
    {
      id: "up",
      name: t("transfers.column.up"),
      number: true,
      value: (peer) => peer.up,
      cell: (peer) => rate(peer.up),
    },
    {
      id: "received",
      name: t("transfers.column.received"),
      number: true,
      hidden: true,
      value: (peer) => peer.received,
      cell: (peer) => size(peer.received),
    },
    {
      id: "sent",
      name: t("transfers.column.sent"),
      number: true,
      hidden: true,
      value: (peer) => peer.sent,
      cell: (peer) => size(peer.sent),
    },
  ]
  return (
    <DataTable
      id='transfer-peers'
      label={t("transfers.details.tabs.peers")}
      columns={columns}
      rows={details.peers}
      rowKey={(peer) => peer.publicKey ?? `${addressText(peer.route)} ${peer.client}`}
      minWidth={640}
    />
  )
}

function Pieces({ details }: { details: TransferDetails }) {
  const { t } = useTranslation()
  const { cells, transfer } = details
  const { groups } = transfer
  if (!groups || cells.length === 0) return <Hint>{t("transfers.details.serves")}</Hint>
  return (
    <>
      <p>
        {t("transfers.details.pieces", { done: number(groups.done), all: number(groups.all) })}{" "}
        {t("transfers.details.cell", { count: Math.ceil(groups.all / cells.length) })}
      </p>
      <div
        role='img'
        aria-label={percent(groups.done / Math.max(1, groups.all))}
        className='mt-2 flex flex-wrap gap-1'
      >
        {cells.map((done, i) => (
          <span
            // The cells are told apart by their place alone.
            key={i}
            title={t("transfers.details.cellShare", { share: percent(done / 100) })}
            className='relative size-4 bg-empty'
          >
            <span
              className='absolute inset-0 bg-forest-500'
              // A run that has begun differs from one that has not.
              style={{ opacity: done === 0 ? 0 : 0.2 + (done / 100) * 0.8 }}
            />
          </span>
        ))}
      </div>
    </>
  )
}

function Sources({ transfer }: { transfer: FileTransfer }) {
  const { t } = useTranslation()
  if (transfer.sources.length === 0) return <Hint>{t("transfers.details.noSources")}</Hint>
  return (
    <ul>
      {transfer.sources.map((source) => (
        <li key={source} className='border-b border-line-soft py-1.5 last:border-0'>
          {source === "bittorrent" ? t("transfers.details.bittorrent") : source}
        </li>
      ))}
    </ul>
  )
}
