import { useState } from "react"
import { Trans, useTranslation } from "react-i18next"
import { Panel, PanelTitle, Segmented } from "@/components/ui"
import { useNode, useStatuses } from "@/services/node/node.hook"
import { WorldMap } from "./WorldMap"

type Layer = "contacts" | "holders"

/** Where the nodes this node knows are, and where the holders of its catalogs are, by country. */
export function NetworkMap() {
  const { t, i18n } = useTranslation()
  const { overview } = useNode()
  const statuses = useStatuses(overview.catalogs.filter((c) => c.kind === "content"))
  const [layer, setLayer] = useState<Layer>("contacts")
  const names = new Intl.DisplayNames([i18n.language], { type: "region" })
  const name = (country: string) => {
    try {
      return names.of(country) ?? country
    } catch {
      return country
    }
  }

  // A holder of several catalogs counts once.
  const holders = new Map<string, string>()
  for (const status of Object.values(statuses)) {
    for (const holder of status?.holders ?? []) {
      if (holder.country) holders.set(holder.publicKey, holder.country)
    }
  }
  const holderCounts: Record<string, number> = {}
  for (const country of holders.values()) holderCounts[country] = (holderCounts[country] ?? 0) + 1
  const counts = layer === "contacts" ? overview.contactCountries : holderCounts
  const ranked = Object.entries(counts).sort(([, a], [, b]) => b - a)
  const placed = ranked.reduce((sum, [, count]) => sum + count, 0)

  return (
    <Panel>
      <PanelTitle note={t(`network.map.${layer}.note`)}>{t("network.map.title")}</PanelTitle>
      <div className='mb-2'>
        <Segmented
          label={t("network.map.layer")}
          value={layer}
          options={[
            ["contacts", t("network.map.contacts.label")],
            ["holders", t("network.map.holders.label")],
          ]}
          change={setLayer}
        />
      </div>
      <div className='flex flex-wrap items-start gap-4'>
        <WorldMap
          counts={counts}
          label={t(`network.map.${layer}.label`)}
          describe={(country, count) =>
            t(`network.map.${layer}.count`, { country: name(country), count })
          }
          className='min-w-0 flex-[3_1_420px]'
        />
        <div className='flex-[1_1_180px] text-sm'>
          {ranked.length === 0 ? (
            <p className='text-muted'>{t(`network.map.${layer}.none`)}</p>
          ) : (
            <>
              <p className='mb-1 text-muted'>
                {t(`network.map.${layer}.placed`, { count: placed })}
              </p>
              <ol className='flex flex-col'>
                {ranked.map(([country, count]) => (
                  <li
                    key={country}
                    className='flex justify-between gap-3 border-b border-line-soft py-1'
                  >
                    <span>{name(country)}</span>
                    <span className='tabular-nums'>{count}</span>
                  </li>
                ))}
              </ol>
            </>
          )}
        </div>
      </div>
      <p className='mt-2 text-xs text-muted'>
        <Trans
          i18nKey='network.map.credit'
          components={{
            source: (
              <a href='https://db-ip.com' target='_blank' rel='noreferrer' className='underline' />
            ),
          }}
        />
      </p>
    </Panel>
  )
}
