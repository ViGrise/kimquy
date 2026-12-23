import { useTranslation } from "react-i18next"
import { Link } from "react-router"
import { NodeName } from "@/components/NodeName"
import { PeerAddress, addressText } from "@/components/PeerAddress"
import { type Column, DataTable, Empty, Loading, Panel, PanelTitle, Problem } from "@/components/ui"
import { networkPath, peerTransfersPath } from "@/config/router"
import { useNetworkMap, useNodeNames } from "@/services/node/node.hook"
import type { MapNode } from "@/services/node/node.type"
import { rate } from "@/utils/format"

/** The nodes this node knows, also those behind a relay, which no map shows. */
export function Contacts() {
  const { t } = useTranslation()
  const map = useNetworkMap(false)
  const names = useNodeNames()
  const contacts = map.data?.nodes.filter((node) => node.contact)
  const columns: Column<MapNode>[] = [
    {
      id: "address",
      name: t("catalog.holders.address"),
      value: (node) => addressText(node.route),
      cell: (node) => <PeerAddress route={node.route} country={node.country} />,
      className: "w-[36%]",
    },
    {
      id: "city",
      name: t("network.known.city"),
      hidden: true,
      value: (node) => node.place?.city,
      cell: (node) => node.place?.city ?? "–",
    },
    {
      id: "node",
      name: t("catalog.holders.node"),
      value: (node) => names[node.id] ?? node.id,
      cell: (node) => <NodeName publicKey={node.id} />,
    },
    {
      id: "connection",
      name: t("network.known.connection"),
      value: (node) => Number(node.route?.address === null),
      cell: (node) =>
        node.route?.address === null ? t("common.peer.relay") : t("network.known.direct"),
    },
    {
      id: "files",
      name: t("network.known.files"),
      number: true,
      value: (node) => node.files,
      cell: (node) =>
        node.files > 0 ? (
          <Link to={peerTransfersPath(node.id)} className='font-semibold text-forest-600'>
            {node.files}
          </Link>
        ) : (
          "–"
        ),
    },
    {
      id: "down",
      name: t("transfers.column.down"),
      number: true,
      hidden: true,
      value: (node) => node.down,
      cell: (node) => rate(node.down),
    },
    {
      id: "up",
      name: t("transfers.column.up"),
      number: true,
      hidden: true,
      value: (node) => node.up,
      cell: (node) => rate(node.up),
    },
  ]
  return (
    <Panel>
      <PanelTitle note={t("network.known.note")}>{t("network.known.title")}</PanelTitle>
      {map.error && <Problem>{map.error.message}</Problem>}
      {map.isPending && <Loading text={t("network.known.loading")} />}
      {contacts?.length === 0 && (
        <Empty title={t("network.noContacts")}>
          <Link to={networkPath("invites")} className='font-semibold text-forest-600'>
            {t("network.join.title")}
          </Link>
        </Empty>
      )}
      {!!contacts?.length && (
        <DataTable
          id='contacts'
          label={t("network.known.title")}
          columns={columns}
          rows={contacts}
          rowKey={(node) => node.id}
          sort={{ column: "files", down: true }}
          minWidth={600}
        />
      )}
    </Panel>
  )
}
