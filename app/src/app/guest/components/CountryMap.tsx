import { useMemo } from "react"
import { useTranslation } from "react-i18next"
import { COUNTRIES, Mark, markAt } from "@/app/network/components/WorldMap"
import { clustersOf } from "@/app/network/map"
import map from "@/assets/world-map.json"
import { useCountryName } from "@/components/Country"
import type { MapNode } from "@/services/node/node.type"

/** A node of which nothing but its country is known. */
const nodeIn = (country: string, n: number): MapNode => ({
  id: `${country} ${n}`,
  route: null,
  country,
  place: null,
  contact: true,
  files: 0,
  down: 0,
  up: 0,
})

/** How many nodes each country has, on a map that stands still. */
export function CountryMap({
  home,
  countries,
}: {
  /** The country of the node whose page this is. */
  home: string | null
  countries: Record<string, number>
}) {
  const { t } = useTranslation()
  const countryName = useCountryName()
  const clusters = useMemo(() => {
    const nodes = Object.entries(countries).flatMap(([country, count]) =>
      Array.from({ length: count }, (_, n) => nodeIn(country, n)),
    )
    return clustersOf(nodes, { country: home, place: null })
  }, [home, countries])
  const taken = new Set(clusters.flatMap((cluster) => cluster.countries))
  return (
    <svg
      role='img'
      aria-label={t("network.map.title")}
      viewBox={`0 0 ${map.width} ${map.height}`}
      className='block h-auto w-full'
    >
      {COUNTRIES.map(([country, d]) => (
        <path
          key={country}
          d={d}
          strokeWidth={0.5}
          className={`stroke-surface ${taken.has(country) ? "fill-land" : "fill-empty"}`}
        />
      ))}
      {clusters.map((cluster) => {
        const at = markAt(cluster, 1)
        const place = cluster.countries.map(countryName).join(", ")
        return (
          <g key={cluster.key}>
            {cluster.home && (
              <g transform={`translate(${cluster.x} ${cluster.y})`}>
                <title>{t("settings.node.title")}</title>
                <circle r={5} className='fill-ink stroke-surface' strokeWidth={1.5} />
                <circle r={1.8} className='fill-surface' />
              </g>
            )}
            {cluster.nodes.length > 0 && (
              <g transform={`translate(${at.x} ${at.y})`}>
                <title>
                  {`${place}, ${t("network.map.nodes", { count: cluster.nodes.length })}`}
                </title>
                <Mark count={cluster.nodes.length} />
              </g>
            )}
          </g>
        )
      })}
    </svg>
  )
}
