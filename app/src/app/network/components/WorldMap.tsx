import { twMerge } from "tailwind-merge"
import { type ReactNode, useMemo, useState } from "react"
import { useTranslation } from "react-i18next"
import { useNavigate } from "react-router"
import map from "@/assets/world-map.json"
import { useCountryName } from "@/components/Country"
import { addressText } from "@/components/PeerAddress"
import { peerTransfersPath } from "@/config/router"
import type { MapNode, NetworkMap } from "@/services/node/node.type"
import { rate } from "@/utils/format"
import { type Cluster, type Point, clustersOf, curve, halfway } from "../map"

const COUNTRIES = Object.entries(map.countries as Record<string, string>)

const sum = (nodes: MapNode[], of: "down" | "up") =>
  nodes.reduce((total, node) => total + node[of], 0)

type Direction = "down" | "up"

/** What a line or a mark stands for. */
interface Shown {
  key: string
  at: Point
  nodes: MapNode[]
  country: string
  /** The URL of the relay it stands for. */
  relay?: string
}

interface Flow extends Shown {
  path: string
  direction: Direction
  rate: number
  /** Whether the line bends up, so there is room above it. */
  above: boolean
}

/** Lines between this node and those it exchanges files with, for each direction. */
function flowsOf(clusters: Cluster[]): Flow[] {
  const home = clusters.find((cluster) => cluster.home)
  if (!home) return []
  return clusters.flatMap((cluster) => {
    const ends: [key: string, at: Point, nodes: MapNode[]][] = cluster.dots.length
      ? cluster.nodes.map((node, i) => [node.id, dotAt(cluster, i), [node]])
      : [[cluster.relay ?? cluster.country, markAt(cluster), cluster.nodes]]
    return ends.flatMap(([key, at, nodes]) =>
      (["down", "up"] as const).flatMap((direction) => {
        const bytes = sum(nodes, direction)
        if (bytes === 0) return []
        const [from, to] = direction === "down" ? [at, home] : [home, at]
        const middle = halfway(from, to)
        return [
          {
            key: `${direction} ${key}`,
            at: middle,
            above: middle.y < (from.y + to.y) / 2,
            nodes,
            country: cluster.country,
            relay: cluster.relay,
            path: curve(from, to),
            direction,
            rate: bytes,
          },
        ]
      }),
    )
  })
}

/** Seconds a pulse takes, in steps, so that small changes of the rate do not make it jump. */
const PACES = [5, 3.8, 2.8, 2]

function paceOf(share: number): number {
  const step = Math.min(PACES.length - 1, Math.floor(Math.sqrt(share) * PACES.length))
  return PACES[step] ?? 5
}

/** A place in the pulse for each line, so they do not beat as one. */
const phaseOf = (key: string) =>
  [...key].reduce((mixed, letter) => (mixed * 31 + letter.charCodeAt(0)) % 997, 7) / 997

/** Pulses on a line, each a bright head with a tail that fades. */
const TAIL = [
  { length: 16, opacity: 0.22, width: 1 },
  { length: 9, opacity: 0.45, width: 1.15 },
  { length: 3, opacity: 1, width: 1.5 },
]

function FlowLine({
  flow,
  fastest,
  dimmed,
  active,
  hover,
  open,
}: {
  flow: Flow
  fastest: number
  dimmed: boolean
  active: boolean
  hover: (on: boolean) => void
  open?: () => void
}) {
  const share = flow.rate / fastest
  const width = 1 + 2 * Math.sqrt(share)
  const seconds = paceOf(share)
  return (
    <g
      fill='none'
      strokeLinecap='round'
      opacity={dimmed ? 0.2 : 1}
      className={twMerge(
        "transition-opacity",
        flow.direction === "down" ? "stroke-forest-500" : "stroke-warn",
      )}
    >
      <path
        d={flow.path}
        strokeWidth={active ? width + 0.8 : width}
        opacity={active ? 0.6 : 0.25}
      />
      {TAIL.map((part) => (
        <path
          key={part.length}
          d={flow.path}
          pathLength={100}
          strokeWidth={width * part.width}
          opacity={part.opacity}
          className='map-pulse'
          style={{
            // Two pulses on each line, whose heads the parts share.
            strokeDasharray: `${part.length} ${50 - part.length}`,
            ["--head" as string]: `${part.length}px`,
            animationDuration: `${seconds}s`,
            animationDelay: `${-phaseOf(flow.key) * seconds}s`,
          }}
        />
      ))}
      {/* A line is thin, so a wider one takes the pointer. */}
      <path
        d={flow.path}
        data-flow={flow.key}
        stroke='transparent'
        strokeWidth={14}
        pointerEvents='stroke'
        onPointerEnter={() => hover(true)}
        onPointerLeave={() => hover(false)}
        onClick={open}
        className={open && "cursor-pointer"}
      />
    </g>
  )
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
  relays,
  home,
  label,
  className,
}: {
  nodes: MapNode[]
  relays: NetworkMap["relays"]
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
        relays,
      ),
    [nodes, home, relays],
  )
  const flows = flowsOf(clusters)
  const fastest = Math.max(1, ...flows.map((flow) => flow.rate))
  const taken = new Set(clusters.map((cluster) => cluster.country))

  /** Opens the transfers of a node alone; many nodes have no such page. */
  const openOf = ([node, ...others]: MapNode[]) =>
    node && others.length === 0 && node.files > 0
      ? () => navigate(peerTransfersPath(node.id))
      : undefined
  const marks = clusters.flatMap((cluster) =>
    cluster.dots.length
      ? cluster.nodes.map((node, i) => ({
          key: node.id,
          at: dotAt(cluster, i),
          nodes: [node],
          country: cluster.country,
          relay: undefined,
          open: openOf([node]),
        }))
      : cluster.nodes.length
        ? [
            {
              key: cluster.relay ?? cluster.country,
              relay: cluster.relay,
              at: markAt(cluster),
              nodes: cluster.nodes,
              country: cluster.country,
              open: openOf(cluster.nodes),
            },
          ]
        : [],
  )
  const line = flows.find((flow) => flow.key === hovered)
  const shown: Shown | undefined = line ?? marks.find((mark) => mark.key === hovered)
  const files = shown?.nodes.reduce((total, node) => total + node.files, 0) ?? 0
  const nameOf = ({ nodes: [first, ...others], country, relay }: Shown) =>
    relay
      ? `${addressText({ address: null, relay })}, ${countryName(country)}`
      : first && others.length === 0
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
          <FlowLine
            key={flow.key}
            flow={flow}
            fastest={fastest}
            active={flow.key === hovered}
            dimmed={
              hovered !== undefined && flow.key !== hovered && !flow.key.endsWith(` ${hovered}`)
            }
            hover={(on) => setHovered(on ? flow.key : undefined)}
            open={openOf(flow.nodes)}
          />
        ))}
        {clusters.map(
          (cluster) =>
            cluster.home && (
              <g key='home' transform={`translate(${cluster.x} ${cluster.y})`}>
                <title>{t("network.map.here")}</title>
                {flows.length > 0 && <circle r={5} className='map-ripple fill-forest-500' />}
                <circle r={5} className='fill-forest-950 stroke-white' strokeWidth={1.5} />
                <circle r={1.8} className='fill-mint-200' />
              </g>
            ),
        )}
        {marks.map((mark) => {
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
              className={twMerge("map-mark", mark.open && "cursor-pointer")}
            >
              <Mark count={mark.nodes.length} relay={!!mark.relay} active={mark.key === hovered} />
            </g>
          )
        })}
      </svg>
      {shown && (
        <Tip at={shown.at} line={line && (line.above ? "above" : "below")}>
          {line && (
            <span
              className={twMerge(
                "block text-xs font-semibold",
                line.direction === "down" ? "text-forest-600" : "text-warn-ink",
              )}
            >
              {t(line.direction === "down" ? "network.map.down" : "network.map.up")}
            </span>
          )}
          <strong className='block font-semibold'>{nameOf(shown)}</strong>
          {shown.relay && (
            <span className='block text-xs text-relay'>
              {t("network.map.relay", { count: shown.nodes.length })}
            </span>
          )}
          {shown.nodes[0]?.id.length === 64 && shown.nodes.length === 1 && (
            <code className='block text-xs text-muted'>{shown.nodes[0].id.slice(0, 24)}</code>
          )}
          {files > 0 && (
            <>
              <span className='block tabular-nums'>
                {line
                  ? rate(line.rate)
                  : `↓ ${rate(sum(shown.nodes, "down"))} ↑ ${rate(sum(shown.nodes, "up"))}`}
              </span>
              {/* Peers may share a file, so the files of several are not added up. */}
              {shown.nodes.length === 1 && (
                <span className='block text-xs text-muted'>
                  {t("network.map.files", { count: files })}
                  {openOf(shown.nodes) && `. ${t("network.map.open")}`}
                </span>
              )}
            </>
          )}
        </Tip>
      )}
    </div>
  )
}

/** A dot for one node, a disc with their number for many, or a diamond in a turning ring for a relay. */
function Mark({ count, relay, active }: { count: number; relay: boolean; active: boolean }) {
  const number = (relay || count > 1) && (
    <text
      y={3.5}
      textAnchor='middle'
      className='pointer-events-none fill-white font-sans text-[10px] font-semibold'
    >
      {count}
    </text>
  )
  if (relay) {
    return (
      <>
        <circle r={9} className='map-ripple fill-relay' />
        <circle r={active ? 15 : 13} className='fill-relay/15' />
        <circle
          r={13}
          fill='none'
          strokeWidth={1.6}
          strokeDasharray='5.2 3 1.2 4.21'
          className='map-orbit stroke-relay'
        />
        <path d='M0 -9.5L9.5 0L0 9.5L-9.5 0z' className='fill-relay stroke-white' />
        {number}
      </>
    )
  }
  const many = count > 1
  return (
    <>
      {active && <circle r={many ? 14 : 7.5} className='fill-forest-500/30' />}
      <circle r={many ? 10 : 3.4} className='fill-forest-600 stroke-white' />
      {number}
    </>
  )
}

/** A note beside a point of the map, on the side with more room, or outside the bend of a line. */
function Tip({ at, line, children }: { at: Point; line?: "above" | "below"; children: ReactNode }) {
  const left = at.x > map.width / 2
  const [x, y] = line ? [0, line === "above" ? -12 : 12] : [left ? -14 : 14, 8]
  return (
    <div
      role='status'
      className={twMerge(
        "pointer-events-none absolute z-10 w-max max-w-64 border border-line-strong bg-white px-2.5 py-1.5 text-sm shadow-lg",
        line ? "-translate-x-1/2" : left && "-translate-x-full",
        line === "above" && "-translate-y-full",
      )}
      style={{
        left: `calc(${(at.x / map.width) * 100}% + ${x}px)`,
        top: `calc(${(at.y / map.height) * 100}% + ${y}px)`,
      }}
    >
      {children}
    </div>
  )
}
