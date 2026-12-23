import { useTranslation } from "react-i18next"
import { Link } from "react-router"
import { FileLabel } from "@/components/FileLabel"
import { NodeName } from "@/components/NodeName"
import { PeerAddress } from "@/components/PeerAddress"
import { Loading, Modal, Pill, Problem, buttonClassName } from "@/components/ui"
import { peerTransfersPath } from "@/config/router"
import { useNodeNames } from "@/services/node/node.hook"
import type { MapNode } from "@/services/node/node.type"
import { useTransfers } from "@/services/transfers/transfers.hook"
import { kindOf } from "@/services/transfers/transfers.type"
import { rate } from "@/utils/format"

/** Files of a node that the dialog lists; its page of transfers has them all. */
const FILES = 6

const Rates = ({ node }: { node: MapNode }) => (
  <span className='whitespace-nowrap text-muted tabular-nums'>
    ↓ {rate(node.down)} ↑ {rate(node.up)}
  </span>
)

/** What is known of a mark or a line of the map: a node with its files, or several nodes. */
export function PeerDialog({
  title,
  note,
  nodes,
  close,
}: {
  title: string
  note?: string
  nodes: MapNode[]
  close: () => void
}) {
  const [first, ...others] = nodes
  return (
    <Modal title={title} close={close}>
      {note && <p className='mb-2 text-sm text-relay'>{note}</p>}
      {first && others.length === 0 ? <One node={first} /> : <Many nodes={nodes} />}
    </Modal>
  )
}

function One({ node }: { node: MapNode }) {
  const { t } = useTranslation()
  const name = useNodeNames()[node.id]
  const moves = node.files > 0
  const transfers = useTransfers({ live: true, peer: node.id, enabled: moves })
  const files = transfers.data ?? []
  return (
    <>
      <dl className='grid grid-cols-[max-content_minmax(0,1fr)] gap-x-5 gap-y-1'>
        <dt className='text-muted'>{t("catalog.holders.address")}</dt>
        <dd className='font-semibold'>
          <PeerAddress route={node.route} country={node.country} />
        </dd>
        {node.place?.city && (
          <>
            <dt className='text-muted'>{t("network.known.city")}</dt>
            <dd>{t("network.map.near", { place: node.place.city })}</dd>
          </>
        )}
        {node.id.length === 64 && (
          <>
            {name && (
              <>
                <dt className='text-muted'>{t("network.map.calls")}</dt>
                <dd>
                  <bdi dir='auto' className='font-semibold wrap-anywhere'>
                    {name}
                  </bdi>
                </dd>
              </>
            )}
            <dt className='text-muted'>{t("catalog.holders.node")}</dt>
            <dd>
              <code className='text-sm break-all'>{node.id}</code>
            </dd>
          </>
        )}
        <dt className='text-muted'>{t("network.map.down")}</dt>
        <dd className='tabular-nums'>{rate(node.down)}</dd>
        <dt className='text-muted'>{t("network.map.up")}</dt>
        <dd className='tabular-nums'>{rate(node.up)}</dd>
      </dl>
      <h3 className='mt-4 mb-1 font-semibold'>
        {moves ? t("network.map.files", { count: node.files }) : t("network.map.still")}
      </h3>
      {transfers.error && <Problem>{transfers.error.message}</Problem>}
      {moves && transfers.isPending && <Loading text={t("transfers.title")} />}
      <ul>
        {files.slice(0, FILES).map((file) => (
          <li
            key={`${file.flow} ${file.content}`}
            className='flex items-center justify-between gap-3 border-t border-line-soft py-1.5'
          >
            <span className='min-w-0 wrap-anywhere'>
              <FileLabel path={file.path ?? ""}>{file.path ?? file.content.slice(0, 12)}</FileLabel>
            </span>
            <Pill tone='neutral'>{t(`transfers.kind.${kindOf(file)}`)}</Pill>
          </li>
        ))}
      </ul>
      {moves && (
        <div className='mt-3 flex justify-end'>
          <Link to={peerTransfersPath(node.id)} className={buttonClassName("main")}>
            {t("network.map.transfers")}
          </Link>
        </div>
      )}
    </>
  )
}

function Many({ nodes }: { nodes: MapNode[] }) {
  const { t } = useTranslation()
  const ranked = [...nodes].sort((a, b) => b.down + b.up - a.down - a.up)
  return (
    <ul className='max-h-[60dvh] overflow-y-auto'>
      {ranked.map((node) => (
        <li
          key={node.id}
          className='flex items-center justify-between gap-3 border-t border-line-soft py-1.5'
        >
          <span className='flex min-w-0 flex-col'>
            <span className='font-semibold'>
              <PeerAddress route={node.route} country={node.country} />
            </span>
            {node.id.length === 64 && <NodeName publicKey={node.id} />}
          </span>
          {node.files > 0 && (
            <span className='flex shrink-0 flex-col items-end text-sm'>
              <Rates node={node} />
              <Link to={peerTransfersPath(node.id)} className='font-semibold text-accent'>
                {t("network.map.transfers")}
              </Link>
            </span>
          )}
        </li>
      ))}
    </ul>
  )
}
