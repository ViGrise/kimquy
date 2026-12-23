import { twMerge } from "tailwind-merge"
import {
  type PointerEvent,
  type ReactNode,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react"
import { useTranslation } from "react-i18next"
import map from "@/assets/world-map.json"
import { useCountryName } from "@/components/Country"
import { NodeName } from "@/components/NodeName"
import { addressText } from "@/components/PeerAddress"
import type { MapNode, NetworkMap } from "@/services/node/node.type"
import { rate } from "@/utils/format"
import {
  type Cluster,
  MOST_ZOOM,
  type Point,
  type View,
  WHOLE,
  between,
  centered,
  clustersOf,
  curve,
  halfway,
  unitOf,
  within,
  zoomed,
} from "../map"
import { PeerDialog } from "./PeerDialog"

export const COUNTRIES = Object.entries(map.countries as Record<string, string>)

const sum = (nodes: MapNode[], of: "down" | "up") =>
  nodes.reduce((total, node) => total + node[of], 0)

type Direction = "down" | "up"

/** What a line or a mark stands for. */
interface Shown {
  key: string
  at: Point
  nodes: MapNode[]
  countries: string[]
  cities: string[]
  /** The URL of the relay it stands for. */
  relay?: string
}

interface Flow extends Shown {
  path: string
  direction: Direction
  rate: number
}

/** Lines between this node and those it exchanges files with, for each direction. */
function flowsOf(clusters: Cluster[], unit: number): Flow[] {
  const home = clusters.find((cluster) => cluster.home)
  if (!home) return []
  return clusters.flatMap((cluster) => {
    const ends: [key: string, at: Point, nodes: MapNode[]][] = cluster.dots.length
      ? cluster.nodes.map((node, i) => [node.id, dotAt(cluster, i), [node]])
      : [[cluster.key, markAt(cluster, unit), cluster.nodes]]
    return ends.flatMap(([key, at, nodes]) =>
      (["down", "up"] as const).flatMap((direction) => {
        const bytes = sum(nodes, direction)
        if (bytes === 0) return []
        const [from, to] = direction === "down" ? [at, home] : [home, at]
        return [
          {
            key: `${direction} ${key}`,
            at: halfway(from, to),
            nodes,
            countries: cluster.countries,
            cities: cluster.cities,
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

/** The place of a pointer in the units of the map. */
function placeOf(event: PointerEvent<SVGGraphicsElement>): Point | undefined {
  const matrix = event.currentTarget.getScreenCTM()
  if (!matrix) return undefined
  const { x, y } = new DOMPoint(event.clientX, event.clientY).matrixTransform(matrix.inverse())
  return { x, y }
}

function FlowLine({
  flow,
  unit,
  fastest,
  dimmed,
  active,
  hover,
  open,
}: {
  flow: Flow
  unit: number
  fastest: number
  dimmed: boolean
  active: boolean
  /** Called with the place of the pointer on the map, and with nothing when it leaves. */
  hover: (at?: Point) => void
  open: () => void
}) {
  const share = flow.rate / fastest
  const width = unit * (1 + 2 * Math.sqrt(share))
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
        strokeWidth={active ? width + 0.8 * unit : width}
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
        strokeWidth={14 * unit}
        pointerEvents='stroke'
        onPointerEnter={(event) => hover(placeOf(event))}
        onPointerMove={(event) => hover(placeOf(event))}
        onPointerLeave={() => hover()}
        onClick={open}
        className='cursor-pointer'
      />
    </g>
  )
}

function dotAt(cluster: Cluster, i: number): Point {
  const dot = cluster.dots[i]
  return { x: cluster.x + (dot?.x ?? 0), y: cluster.y + (dot?.y ?? 0) }
}

/** The mark for many nodes, beside this node in its own country. */
export const markAt = ({ x, y, home }: Cluster, unit: number): Point => ({
  x: home ? x + 15 * unit : x,
  y,
})

/** How long the map takes to another zoom, in milliseconds. */
const GLIDE = 420

/** The part of the map that is shown, which buttons, a pinch and a drag change. */
function useView() {
  const svg = useRef<SVGSVGElement>(null)
  const [view, setView] = useState<View>(WHOLE)
  const drag = useRef<{ x: number; y: number; moved: boolean }>(undefined)
  const [dragging, setDragging] = useState(false)

  // Whether the person chose what the middle shows, by a drag or a pinch.
  const [aimed, setAimed] = useState(false)

  /** Where a move that runs ends, so that clicks in a row add up. */
  const target = useRef<View>(undefined)
  const frame = useRef(0)
  const stop = useCallback(() => {
    cancelAnimationFrame(frame.current)
    target.current = undefined
  }, [])
  useEffect(() => stop, [stop])

  const glide = (to: View) => {
    stop()
    if (window.matchMedia?.("(prefers-reduced-motion: reduce)").matches) {
      setView(to)
      return
    }
    target.current = to
    const from = view
    // The clock of the frames, which may differ from others.
    let began: number | undefined
    const step = (now: number) => {
      began ??= now
      const share = Math.min(1, (now - began) / GLIDE)
      if (share === 1) {
        target.current = undefined
        setView(to)
        return
      }
      setView(between(from, to, 1 - (1 - share) ** 3))
      frame.current = requestAnimationFrame(step)
    }
    frame.current = requestAnimationFrame(step)
  }

  /** Enlarges around `home` until the person looks elsewhere, then around the middle. */
  const zoom = (factor: number, home?: Point) => {
    const now = target.current ?? view
    const middle = { x: now.x + map.width / now.zoom / 2, y: now.y + map.height / now.zoom / 2 }
    glide(centered(now, factor, (!aimed && home) || middle))
  }
  const reset = () => {
    glide(WHOLE)
    setAimed(false)
  }

  // A pinch arrives as a wheel with ctrlKey. React listens to wheels
  // passively, which could not keep the page from zooming.
  useEffect(() => {
    const shown = svg.current
    const pinch = (event: WheelEvent) => {
      const matrix = shown?.getScreenCTM()
      if (!(event.ctrlKey || event.metaKey) || !matrix) return
      event.preventDefault()
      const at = new DOMPoint(event.clientX, event.clientY).matrixTransform(matrix.inverse())
      stop()
      setView((now) => zoomed(now, Math.exp(-event.deltaY / 120), at))
      setAimed(true)
    }
    shown?.addEventListener("wheel", pinch, { passive: false })
    return () => shown?.removeEventListener("wheel", pinch)
  }, [stop])

  const end = () => {
    drag.current = undefined
    setDragging(false)
  }
  const handlers = {
    onPointerDown: (event: PointerEvent) => {
      if (event.button === 0 && view.zoom > 1) {
        drag.current = { x: event.clientX, y: event.clientY, moved: false }
      }
    },
    onPointerMove: (event: PointerEvent) => {
      const from = drag.current
      const width = svg.current?.clientWidth
      if (!from || !width) return
      const [dx, dy] = [event.clientX - from.x, event.clientY - from.y]
      // A click on a node may move a little.
      if (!from.moved && Math.hypot(dx, dy) < 4) return
      if (!from.moved) {
        svg.current?.setPointerCapture(event.pointerId)
        stop()
        setDragging(true)
        setAimed(true)
      }
      drag.current = { x: event.clientX, y: event.clientY, moved: true }
      setView((now) => {
        const scale = map.width / now.zoom / width
        return within({ ...now, x: now.x - dx * scale, y: now.y - dy * scale })
      })
    },
    onPointerUp: end,
    onPointerCancel: end,
  }
  return { svg, view, zoom, reset, dragging, handlers }
}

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
  /** Where this node is. */
  home: Pick<NetworkMap, "country" | "place">
  label: string
  className?: string
}) {
  const { t } = useTranslation()
  const countryName = useCountryName()
  const [opened, setOpened] = useState<Shown>()
  const [hovered, setHovered] = useState<string>()
  const { svg, view, zoom, reset, dragging, handlers } = useView()
  const unit = unitOf(view.zoom)
  const pixel = 1 / view.zoom
  /** Where the pointer is on a line, whose middle may be out of sight. */
  const [pointer, setPointer] = useState<Point>()
  // The order by rate changes by the second; places do not.
  const clusters = useMemo(
    () =>
      clustersOf(
        [...nodes].sort((a, b) => a.id.localeCompare(b.id)),
        home,
        relays,
        unit,
        pixel,
      ),
    [nodes, home, relays, unit, pixel],
  )
  const homeAt = clusters.find((cluster) => cluster.home)
  const flows = flowsOf(clusters, unit)
  const fastest = Math.max(1, ...flows.map((flow) => flow.rate))
  const taken = new Set(clusters.flatMap((cluster) => cluster.countries))

  const marks = clusters.flatMap((cluster) =>
    cluster.dots.length
      ? cluster.nodes.map((node, i) => ({
          key: node.id,
          at: dotAt(cluster, i),
          nodes: [node],
          countries: node.country ? [node.country] : [],
          cities: node.place?.city ? [node.place.city] : [],
          relay: undefined,
        }))
      : cluster.nodes.length
        ? [
            {
              key: cluster.key,
              relay: cluster.relay,
              at: markAt(cluster, unit),
              nodes: cluster.nodes,
              countries: cluster.countries,
              cities: cluster.cities,
            },
          ]
        : [],
  )
  const line = flows.find((flow) => flow.key === hovered)
  const shown: Shown | undefined = line ?? marks.find((mark) => mark.key === hovered)
  const files = shown?.nodes.reduce((total, node) => total + node.files, 0) ?? 0
  const whereOf = ({ cities, countries }: Shown) => {
    const country = countries.map(countryName).join(", ")
    return cities.length === 1
      ? t("network.map.near", { place: `${cities[0]}, ${country}` })
      : country
  }
  const nameOf = (one: Shown) => {
    const [first, ...others] = one.nodes
    if (one.relay) return `${addressText({ address: null, relay: one.relay })}, ${whereOf(one)}`
    return first && others.length === 0
      ? `${addressText(first.route) ?? first.id.slice(0, 12)}, ${whereOf(one)}`
      : `${whereOf(one)}, ${t("network.map.nodes", { count: others.length + 1 })}`
  }

  return (
    <div className={twMerge("relative", className)}>
      <svg
        role='group'
        aria-label={label}
        ref={svg}
        viewBox={`${view.x} ${view.y} ${map.width * pixel} ${map.height * pixel}`}
        className={twMerge(
          "block h-auto w-full",
          view.zoom > 1 && (dragging ? "cursor-grabbing" : "cursor-grab"),
        )}
        // Enlarged, a finger moves the map; otherwise it scrolls the page.
        style={{ touchAction: view.zoom > 1 ? "none" : "auto" }}
        {...handlers}
      >
        {COUNTRIES.map(([country, d]) => (
          <path
            key={country}
            d={d}
            strokeWidth={0.5 * pixel}
            className={twMerge("stroke-surface", taken.has(country) ? "fill-land" : "fill-empty")}
          />
        ))}
        {flows.map((flow) => (
          <FlowLine
            key={flow.key}
            flow={flow}
            unit={unit}
            fastest={fastest}
            active={flow.key === hovered}
            dimmed={
              hovered !== undefined && flow.key !== hovered && !flow.key.endsWith(` ${hovered}`)
            }
            hover={(at) => {
              setHovered(at && flow.key)
              setPointer(at)
            }}
            open={() => setOpened(flow)}
          />
        ))}
        {clusters.map(
          (cluster) =>
            cluster.home && (
              <g key='home' transform={`translate(${cluster.x} ${cluster.y}) scale(${unit})`}>
                <title>{t("network.map.here")}</title>
                {flows.length > 0 && <circle r={5} className='map-ripple fill-forest-500' />}
                <circle r={5} className='fill-ink stroke-surface' strokeWidth={1.5} />
                <circle r={1.8} className='fill-surface' />
              </g>
            ),
        )}
        {marks.map((mark) => {
          return (
            <g
              key={mark.key}
              transform={`translate(${mark.at.x} ${mark.at.y}) scale(${unit})`}
              role='button'
              aria-label={nameOf(mark)}
              tabIndex={0}
              onPointerEnter={() => setHovered(mark.key)}
              onPointerLeave={() => setHovered(undefined)}
              onFocus={() => setHovered(mark.key)}
              onBlur={() => setHovered(undefined)}
              onClick={() => setOpened(mark)}
              onKeyDown={(event) => {
                if (event.key !== "Enter" && event.key !== " ") return
                event.preventDefault()
                setOpened(mark)
              }}
              className='map-mark cursor-pointer'
            >
              <Mark count={mark.nodes.length} relay={!!mark.relay} active={mark.key === hovered} />
            </g>
          )
        })}
      </svg>
      <div className='absolute bottom-1 start-1 flex border border-line-strong bg-surface/60 backdrop-blur-xs hover:bg-surface/90'>
        {(
          [
            ["zoomIn", "+", () => zoom(1.8, homeAt), view.zoom < MOST_ZOOM],
            ["zoomOut", "−", () => zoom(1 / 1.8, homeAt), view.zoom > 1],
            ["whole", "1:1", reset, view.zoom > 1],
          ] as const
        ).map(([name, sign, act, usable]) => (
          <button
            key={name}
            type='button'
            aria-label={t(`network.map.${name}`)}
            title={t(`network.map.${name}`)}
            disabled={!usable}
            onClick={act}
            className='grid h-control min-w-control place-items-center px-1.5 text-sm font-semibold not-first:border-s not-first:border-line hover:bg-tint disabled:text-muted/50 disabled:hover:bg-transparent'
          >
            {sign}
          </button>
        ))}
      </div>
      {shown && !dragging && !opened && (
        <Tip view={view} at={(line && pointer) ?? shown.at} size={line ? 0 : unit / pixel}>
          {line && (
            <span
              className={twMerge(
                "block text-xs font-semibold",
                line.direction === "down" ? "text-accent" : "text-warn-ink",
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
            <NodeName publicKey={shown.nodes[0].id} />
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
                </span>
              )}
            </>
          )}
          <span className='block text-xs text-muted'>{t("network.map.open")}</span>
        </Tip>
      )}
      {opened && (
        <PeerDialog
          title={nameOf(opened)}
          note={opened.relay && t("network.map.relay", { count: opened.nodes.length })}
          // What moves changes while the dialog is open.
          nodes={opened.nodes.map((node) => nodes.find((now) => now.id === node.id) ?? node)}
          close={() => setOpened(undefined)}
        />
      )}
    </div>
  )
}

/** A dot for one node, a disc with their number for many, or a diamond in a turning ring for a relay. */
export function Mark({
  count,
  relay = false,
  active = false,
}: {
  count: number
  relay?: boolean
  active?: boolean
}) {
  const number = (relay || count > 1) && (
    <text
      y={3.5}
      textAnchor='middle'
      className='pointer-events-none fill-surface font-sans text-[10px] font-semibold'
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
        <path d='M0 -9.5L9.5 0L0 9.5L-9.5 0z' className='fill-relay stroke-surface' />
        {number}
      </>
    )
  }
  const many = count > 1
  return (
    <>
      {active && <circle r={many ? 14 : 7.5} className='fill-forest-500/30' />}
      <circle r={many ? 10 : 3.4} className='fill-accent stroke-surface' />
      {number}
    </>
  )
}

/** A note beside a point of the map, on the side with more room, and never beyond what is shown. */
function Tip({
  view,
  at,
  size,
  children,
}: {
  view: View
  at: Point
  /** How much larger than usual the mark at the point is; 0 for a line. */
  size: number
  children: ReactNode
}) {
  const share = (value: number, from: number, whole: number) =>
    Math.min(1, Math.max(0, ((value - from) * view.zoom) / whole))
  const across = share(at.x, view.x, map.width)
  const down = share(at.y, view.y, map.height)
  const [left, up] = [across > 0.5, down > 0.5]
  const gap = 8 + 5 * size
  return (
    <div
      role='status'
      className={twMerge(
        "pointer-events-none absolute z-10 w-max max-w-64 border border-line-strong bg-surface px-2.5 py-1.5 text-sm shadow-lg",
        left && "-translate-x-full",
        up && "-translate-y-full",
      )}
      style={{
        left: `calc(${across * 100}% + ${left ? -gap : gap}px)`,
        top: `calc(${down * 100}% + ${up ? -gap : gap}px)`,
      }}
    >
      {children}
    </div>
  )
}
