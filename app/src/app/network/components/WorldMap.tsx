import { twMerge } from "tailwind-merge"
import { type ReactNode, useMemo, useState } from "react"
import { useTranslation } from "react-i18next"
import { useNavigate } from "react-router"
import map from "@/assets/world-map.json"
import { useCountryName } from "@/components/Country"
import { addressText } from "@/components/PeerAddress"
import { peerTransfersPath } from "@/config/router"
import type { MapNode } from "@/services/node/node.type"
import { rate } from "@/utils/format"
import { type Cluster, type Point, clustersOf, curve } from "../map"

const COUNTRIES = Object.entries(map.countries as Record<string, string>)

const sum = (nodes: MapNode[], of: "down" | "up") =>
  nodes.reduce((total, node) => total + node[of], 0)

interface Flow {
  key: string
  path: string
  direction: "down" | "up"
  rate: number
}

/** Lines between this node and those it exchanges files with, for each direction. */
function flowsOf(clusters: Cluster[]): Flow[] {
  const home = clusters.find((cluster) => cluster.home)
  if (!home) return []
  return clusters.flatMap((cluster) => {
    const ends: [key: string, at: Point, nodes: MapNode[]][] = cluster.dots.length
      ? cluster.nodes.map((node, i) => [node.id, dotAt(cluster, i), [node]])
      : [[cluster.country, markAt(cluster), cluster.nodes]]
    return ends.flatMap(([key, at, nodes]) =>
      (["down", "up"] as const).flatMap((direction) => {
        const bytes = sum(nodes, direction)
        if (bytes === 0) return []
        const path = direction === "down" ? curve(at, home) : curve(home, at)
        return [{ key: `${direction} ${key}`, path, direction, rate: bytes }]
      }),
    )
  })
}

function dotAt(cluster: Cluster, i: number): Point {
  const dot = cluster.dots[i]
  return { x: cluster.x + (dot?.x ?? 0), y: cluster.y + (dot?.y ?? 0) }
}

/** The mark for many nodes, beside this node in its own country. */
const markAt = ({ x, y, home }: Cluster): Point => ({ x: home ? x + 15 : x, y })

/** A map of the world with a dot for each node, and the traffic of this one as moving lines. */
export function WorldMap({
  nodes,
  home,
  label,
  className,
}: {
  nodes: MapNode[]
  /** The country of this node. */
  home: string | null
  label: string
  className?: string
}) {
  const { t } = useTranslation()
  const countryName = useCountryName()
  const navigate = useNavigate()
  const [hovered, setHovered] = useState<string>()
  // The order by rate changes by the second; places do not.
  const clusters = useMemo(
    () =>
      clustersOf(
        [...nodes].sort((a, b) => a.id.localeCompare(b.id)),
        home,
      ),
    [nodes, home],
  )
  const flows = flowsOf(clusters)
  const fastest = Math.max(1, ...flows.map((flow) => flow.rate))
  const taken = new Set(clusters.map((cluster) => cluster.country))

  const marks = clusters.flatMap((cluster) =>
    cluster.dots.length
      ? cluster.nodes.map((node, i) => ({
          key: node.id,
          at: dotAt(cluster, i),
          nodes: [node],
          country: cluster.country,
          open: node.files > 0 ? () => navigate(peerTransfersPath(node.id)) : undefined,
        }))
      : cluster.nodes.length
        ? [
            {
              key: cluster.country,
              at: markAt(cluster),
              nodes: cluster.nodes,
              country: cluster.country,
              open: undefined,
            },
          ]
        : [],
  )
  const shown = marks.find((mark) => mark.key === hovered)
  const nameOf = ({ nodes: [first, ...others], country }: (typeof marks)[number]) =>
    first && others.length === 0
      ? `${addressText(first.route) ?? first.id.slice(0, 12)}, ${countryName(country)}`
      : `${countryName(country)}, ${t("network.map.nodes", { count: others.length + 1 })}`

  return (
    <div className={twMerge("relative", className)}>
      <svg
        role='group'
        aria-label={label}
        viewBox={`0 0 ${map.width} ${map.height}`}
        className='block h-auto w-full'
      >
        {COUNTRIES.map(([country, d]) => (
          <path
            key={country}
            d={d}
            stroke='#ffffff'
            strokeWidth={0.5}
            className={taken.has(country) ? "fill-mint-200" : "fill-empty"}
          />
        ))}
        {flows.map((flow) => (
          <g
            key={flow.key}
            fill='none'
            strokeLinecap='round'
            strokeWidth={1 + 2.5 * Math.sqrt(flow.rate / fastest)}
            className={flow.direction === "down" ? "stroke-forest-600" : "stroke-warn"}
          >
            <path d={flow.path} opacity={0.3} />
            <path d={flow.path} className='map-flow' />
          </g>
        ))}
        {clusters.map(
          (cluster) =>
            cluster.home && (
              <g key='home' transform={`translate(${cluster.x} ${cluster.y})`}>
                <title>{t("network.map.here")}</title>
                <circle r={5} className='fill-forest-950 stroke-white' strokeWidth={1.5} />
                <circle r={1.8} className='fill-mint-200' />
              </g>
            ),
        )}
        {marks.map((mark) => {
          const many = mark.nodes.length > 1
          return (
            <g
              key={mark.key}
              transform={`translate(${mark.at.x} ${mark.at.y})`}
              role={mark.open ? "link" : "img"}
              aria-label={nameOf(mark)}
              tabIndex={0}
              onPointerEnter={() => setHovered(mark.key)}
              onPointerLeave={() => setHovered(undefined)}
              onFocus={() => setHovered(mark.key)}
              onBlur={() => setHovered(undefined)}
              onClick={mark.open}
              onKeyDown={(event) => event.key === "Enter" && mark.open?.()}
              className={mark.open && "cursor-pointer"}
            >
              <circle
                r={many ? 10 : 3.4}
                strokeWidth={mark.key === hovered ? 2 : 1}
                className={twMerge(
                  "fill-forest-600 stroke-white",
                  mark.key === hovered && "stroke-ink",
                )}
              />
              {many && (
                <text
                  y={3.5}
                  textAnchor='middle'
                  className='fill-white font-sans text-[10px] font-semibold'
                >
                  {mark.nodes.length}
                </text>
              )}
            </g>
          )
        })}
      </svg>
      {shown && (
        <Tip at={shown.at}>
          <strong className='block font-semibold'>{nameOf(shown)}</strong>
          {shown.nodes.length === 1 && shown.nodes[0]?.id.length === 64 && (
            <code className='block text-xs text-muted'>{shown.nodes[0].id.slice(0, 24)}</code>
          )}
          {shown.nodes.some((node) => node.files > 0) && (
            <span className='block tabular-nums'>
              ↓ {rate(sum(shown.nodes, "down"))} ↑ {rate(sum(shown.nodes, "up"))}
            </span>
          )}
          {shown.open && (
            <span className='block text-xs text-muted'>
              {t("network.map.files", { count: shown.nodes[0]?.files ?? 0 })}.{" "}
              {t("network.map.open")}
            </span>
          )}
        </Tip>
      )}
    </div>
  )
}

/** A note beside a point of the map, on the side with more room. */
function Tip({ at, children }: { at: Point; children: ReactNode }) {
  const left = at.x > map.width / 2
  return (
    <div
      role='status'
      className={twMerge(
        "pointer-events-none absolute z-10 w-max max-w-64 border border-line-strong bg-white px-2.5 py-1.5 text-sm shadow-lg",
        left ? "-translate-x-full" : "",
      )}
      style={{
        left: `calc(${(at.x / map.width) * 100}% + ${left ? -14 : 14}px)`,
        top: `calc(${(at.y / map.height) * 100}% + 8px)`,
      }}
    >
      {children}
    </div>
  )
}
