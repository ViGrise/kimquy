import { useState } from "react"
import { Trans, useTranslation } from "react-i18next"
import { Country } from "@/components/Country"
import { Loading, Panel, PanelTitle, Problem, Segmented, Switch } from "@/components/ui"
import { useNetworkMap, useNode, useStatuses } from "@/services/node/node.hook"
import type { MapNode, NetworkMap as Network } from "@/services/node/node.type"
import { optionValue, useOptions, useSetOptions } from "@/services/options/options.hook"
import { rate } from "@/utils/format"
import { isChanging } from "@/utils/options"
import { WorldMap } from "./WorldMap"

const NOWHERE = { country: null, place: null }
const NO_RELAYS: Network["relays"] = []

type Layer = "live" | "contacts" | "holders"

/** The nodes on a map: those this node exchanges files with, those it knows, or the holders of its catalogs. */
export function NetworkMap() {
  const { t } = useTranslation()
  const { overview } = useNode()
  const statuses = useStatuses(overview.catalogs.filter((c) => c.kind === "content"))
  const [layer, setLayer] = useState<Layer>("live")
  const map = useNetworkMap(layer === "live")

  const known = map.data?.nodes ?? []
  let nodes: MapNode[]
  if (layer === "live") nodes = known.filter((node) => node.files > 0)
  else if (layer === "contacts") nodes = known.filter((node) => node.contact)
  else {
    // A holder of several catalogs counts once.
    const holders = new Map<string, MapNode>()
    const places = new Map(known.map((node) => [node.id, node.place]))
    for (const status of Object.values(statuses)) {
      for (const { publicKey, route, country, thisNode } of status?.holders ?? []) {
        if (thisNode) continue
        const still = {
          place: places.get(publicKey) ?? null,
          contact: false,
          files: 0,
          down: 0,
          up: 0,
        }
        holders.set(publicKey, { id: publicKey, route, country, ...still })
      }
    }
    nodes = [...holders.values()]
  }
  // What stands still on the map moves nothing.
  const drawn = layer === "live" ? nodes : nodes.map((node) => ({ ...node, down: 0, up: 0 }))
  const placed = nodes.filter((node) => node.country)
  const relays = map.data?.relays ?? NO_RELAYS
  const onMap = new Set(relays.filter((relay) => relay.country).map((relay) => relay.url))
  const behind = nodes.filter((node) => node.route?.relay && onMap.has(node.route.relay)).length
  const unplaced = nodes.length - placed.length - behind
  const countries = new Map<string, MapNode[]>()
  for (const node of placed) {
    const members = countries.get(node.country ?? "") ?? []
    countries.set(node.country ?? "", [...members, node])
  }
  const total = (members: MapNode[], of: "down" | "up") =>
    members.reduce((sum, node) => sum + node[of], 0)
  const ranked = [...countries].sort(
    ([a, one], [b, other]) => other.length - one.length || a.localeCompare(b),
  )
  const home = map.data ?? NOWHERE
  const options = useOptions()
  const set = useSetOptions()
  const cities = optionValue(options.data, "ip_data.city") === true

  return (
    <Panel>
      <PanelTitle note={t(`network.map.${layer}.note`)}>{t("network.map.title")}</PanelTitle>
      <div className='mb-2 flex flex-wrap items-center gap-x-5 gap-y-2'>
        <Segmented
          label={t("network.map.layer")}
          value={layer}
          options={[
            ["live", t("network.map.live.label")],
            ["contacts", t("network.map.contacts.label")],
            ["holders", t("network.map.holders.label")],
          ]}
          change={setLayer}
        />
        {layer === "live" && (
          <p className='flex flex-wrap gap-x-5 text-sm text-muted'>
            <Key color='bg-forest-600' text={t("network.map.down")} />
            <Key color='bg-warn' text={t("network.map.up")} />
            {behind > 0 && (
              <span className='inline-flex items-center gap-2'>
                <span className='size-2.5 rotate-45 bg-relay' />
                {t("common.peer.relay")}
              </span>
            )}
          </p>
        )}
      </div>
      <div className='mb-2 flex flex-wrap items-center gap-x-3 text-sm'>
        <Switch
          labelledBy='map-cities'
          on={cities}
          busy={isChanging(set, "ip_data.city")}
          disabled={options.isPending}
          change={(on) =>
            set.mutate({
              options: { "ip_data.city": on },
              done: on ? t("network.map.citiesOn") : t("network.map.citiesOff"),
            })
          }
        />
        <span id='map-cities' className='font-semibold'>
          {t("network.map.cities")}
        </span>
        <span className='text-muted'>
          {cities && map.data && !map.data.cities ? (
            <Loading text={t("network.map.citiesLoading")} />
          ) : (
            t("network.map.citiesNote")
          )}
        </span>
      </div>
      {set.error && <Problem>{set.error.message}</Problem>}
      {map.error && <Problem>{map.error.message}</Problem>}
      <div className='flex flex-wrap items-start gap-4'>
        <WorldMap
          nodes={drawn}
          relays={relays}
          home={home}
          label={t(`network.map.${layer}.label`)}
          className='min-w-0 flex-[3_1_420px]'
        />
        <div className='flex-[1_1_220px] text-sm'>
          {ranked.length === 0 ? (
            <p className='text-muted'>{t(`network.map.${layer}.none`)}</p>
          ) : (
            <>
              <p className='mb-1 text-muted'>
                {t(`network.map.${layer}.placed`, { count: placed.length })}
              </p>
              <ol className='flex max-h-96 flex-col overflow-y-auto'>
                {ranked.map(([country, members]) => (
                  <li
                    key={country}
                    className='flex flex-wrap items-center justify-between gap-x-3 border-b border-line-soft py-1 tabular-nums'
                  >
                    <Country code={country} />
                    <span className='flex gap-3'>
                      {layer === "live" && (
                        <span className='text-muted'>
                          ↓ {rate(total(members, "down"))} ↑ {rate(total(members, "up"))}
                        </span>
                      )}
                      {members.length}
                    </span>
                  </li>
                ))}
              </ol>
            </>
          )}
          {behind > 0 && (
            <p className='mt-2 text-relay'>{t("network.map.behind", { count: behind })}</p>
          )}
          {unplaced > 0 && (
            <p className='mt-2 text-muted'>{t("network.map.unplaced", { count: unplaced })}</p>
          )}
          {layer === "live" && placed.length > 0 && !home.country && !home.place && (
            <p className='mt-2 text-muted'>{t("network.map.noHome")}</p>
          )}
        </div>
      </div>
      <p className='mt-2 text-xs text-muted'>
        {t(map.data?.cities ? "network.map.aboutCities" : "network.map.about")}{" "}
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

const Key = ({ color, text }: { color: string; text: string }) => (
  <span className='inline-flex items-center gap-1.5'>
    <span className={`h-1 w-4 ${color}`} />
    {text}
  </span>
)
