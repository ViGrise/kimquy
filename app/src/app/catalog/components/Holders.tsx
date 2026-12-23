import { useTranslation } from "react-i18next"
import { NodeName } from "@/components/NodeName"
import { PeerAddress, addressText } from "@/components/PeerAddress"
import { type Column, DataTable, Loading, Panel, PanelTitle, Pill, Problem } from "@/components/ui"
import { useNodeNames, useStatus } from "@/services/node/node.hook"
import type { Catalog, Holder } from "@/services/node/node.type"
import { size } from "@/utils/format"

const STANDING_TONES = { proven: "good", unproven: "quiet", lost: "bad" } as const
const DAY = 86_400

/** The nodes that give a catalog space, as the last status saw them. */
export function Holders({ catalog }: { catalog: Catalog }) {
  const { t } = useTranslation()
  const status = useStatus(catalog.id)
  const names = useNodeNames()
  const holders = status.data?.holders
  if (!holders) {
    return (
      <Panel>
        {status.error ? (
          <Problem>{status.error.message}</Problem>
        ) : (
          <Loading text={t("catalog.pieces.asking")} />
        )}
      </Panel>
    )
  }
  const asked = status.dataUpdatedAt / 1000
  const days = (holder: Holder) =>
    holder.provenSince === null ? null : Math.max(0, Math.floor((asked - holder.provenSince) / DAY))
  const columns: Column<Holder>[] = [
    {
      id: "address",
      name: t("catalog.holders.address"),
      value: (h) => addressText(h.route),
      cell: (h) =>
        h.thisNode ? (
          <Pill tone='good'>{t("catalog.about.thisNode")}</Pill>
        ) : (
          <PeerAddress route={h.route} country={h.country} declaredCountry={h.declaredCountry} />
        ),
      className: "w-[34%]",
    },
    {
      id: "node",
      name: t("catalog.holders.node"),
      value: (h) => names[h.publicKey] ?? h.publicKey,
      cell: (h) => <NodeName publicKey={h.publicKey} />,
    },
    {
      id: "network",
      name: t("catalog.holders.network"),
      hidden: true,
      value: (h) => h.network,
      cell: (h) => h.network ?? "–",
    },
    {
      id: "standing",
      name: t("catalog.holders.standing"),
      value: (h) => t(`catalog.holders.is.${h.standing}`),
      cell: (h) => (
        <Pill tone={STANDING_TONES[h.standing]}>{t(`catalog.holders.is.${h.standing}`)}</Pill>
      ),
    },
    {
      id: "proven",
      name: t("catalog.holders.provenFor"),
      number: true,
      value: days,
      cell: (h) => {
        const count = days(h)
        return count === null ? "–" : t("catalog.holders.days", { count })
      },
    },
    {
      id: "space",
      name: t("catalog.holders.space"),
      number: true,
      value: (h) => h.space,
      cell: (h) => size(h.space),
    },
    {
      id: "answered",
      name: t("catalog.holders.answered"),
      value: (h) => Number(h.answered),
      cell: (h) => t(h.answered ? "catalog.holders.yes" : "catalog.holders.no"),
    },
  ]
  return (
    <Panel>
      <PanelTitle note={t("catalog.holders.note", { count: holders.length })}>
        {t("catalog.holders.title")}
      </PanelTitle>
      <DataTable
        id='holders'
        label={t("catalog.holders.title")}
        columns={columns}
        rows={holders}
        rowKey={(h) => h.publicKey}
        minWidth={760}
      />
    </Panel>
  )
}
