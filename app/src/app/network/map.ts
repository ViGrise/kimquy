import map from "@/assets/world-map.json"
import type { MapNode, NetworkMap, Place } from "@/services/node/node.type"

export interface Point {
  x: number
  y: number
}

/** The nodes of a country or a city, each a dot, or one mark for all when they are many; or a relay with the nodes behind it. */
export interface Cluster extends Point {
  key: string
  /** The URL of the relay. */
  relay?: string
  countries: string[]
  /** The cities its nodes are in; empty for nodes that are only known by country. */
  cities: string[]
  nodes: MapNode[]
  /** Whether this node is in it, at its middle. */
  home: boolean
  /** Where each node is drawn, from the middle; empty when one mark stands for all. */
  dots: Point[]
  radius: number
}

const CENTERS = map.centers as unknown as Record<string, [number, number]>

/** Most nodes of a place that are drawn one by one. */
const DOTS = 7
/** Between the middles of two dots. */
const SPACING = 7
const MARK = 11
const RELAY = 13
/** Between two clusters. */
const GAP = 3
/** Cities closer than this are drawn as one. */
const TOGETHER = 9
const ROUNDS = 40

/** The point of a longitude and a latitude, in the Equal Earth projection the map is drawn in. */
export function pointOf({ latitude, longitude }: Place): Point {
  const [a1, a2, a3, a4] = [1.340264, -0.081106, 0.000893, 0.003796]
  const flat = Math.sqrt(3) / 2
  const angle = Math.asin(flat * Math.sin((latitude * Math.PI) / 180))
  const square = angle * angle
  const sixth = square ** 3
  const x =
    (((longitude * Math.PI) / 180) * Math.cos(angle)) /
    (flat * (a1 + 3 * a2 * square + sixth * (7 * a3 + 9 * a4 * square)))
  const y = angle * (a1 + a2 * square + sixth * (a3 + a4 * square))
  const [left = 0, top = 0] = map.translate
  return { x: left + map.scale * x, y: top - map.scale * y }
}

/** A place near the middle for the dot number `n`, on a spiral that fills evenly. */
function onSpiral(n: number, unit: number): Point {
  const angle = n * 2.4
  const distance = SPACING * unit * Math.sqrt(n)
  return { x: Math.cos(angle) * distance, y: Math.sin(angle) * distance }
}

/** Nodes on their way to a cluster. */
interface Spot extends Point {
  key: string
  exact: boolean
  countries: string[]
  cities: string[]
  nodes: MapNode[]
  home: boolean
}

function spotsOf(
  nodes: MapNode[],
  home: Pick<NetworkMap, "country" | "place">,
  pixel: number,
): Spot[] {
  const spots: Spot[] = []
  const put = (country: string | null, place: Place | null, node?: MapNode) => {
    const center = country ? CENTERS[country] : undefined
    const at = place ? pointOf(place) : center && { x: center[0], y: center[1] }
    if (!at) return
    const exact = place !== null
    const near = spots.find(
      (spot) =>
        spot.exact === exact &&
        (exact
          ? Math.hypot(spot.x - at.x, spot.y - at.y) < TOGETHER * pixel
          : spot.key === country),
    )
    const spot = near ?? {
      ...at,
      key: exact ? `${at.x.toFixed(1)} ${at.y.toFixed(1)}` : (country ?? ""),
      exact,
      countries: [],
      cities: [],
      nodes: [],
      home: false,
    }
    if (!near) spots.push(spot)
    if (country && !spot.countries.includes(country)) spot.countries.push(country)
    if (place?.city && !spot.cities.includes(place.city)) spot.cities.push(place.city)
    if (node) spot.nodes.push(node)
    else spot.home = true
  }
  put(home.country, home.place)
  for (const node of nodes) put(node.country, node.place, node)
  return spots
}

/**
 * Places nodes by city or country, or at their relay, and moves apart what
 * would overlap. `unit` is what a mark is drawn in, and `pixel` what a pixel
 * of the screen is, both in the units of the map: marks grow less than the
 * map does, while cities part as soon as there is room to tell them apart.
 */
export function clustersOf(
  nodes: MapNode[],
  home: Pick<NetworkMap, "country" | "place">,
  relays: NetworkMap["relays"] = [],
  unit = 1,
  pixel = unit,
): Cluster[] {
  const clusters = spotsOf(nodes, home, pixel).map((spot): Cluster => {
    // The middle is kept for this node.
    const first = spot.home ? 1 : 0
    const count = spot.nodes.length
    const alone = count <= DOTS
    return {
      ...spot,
      dots: alone ? spot.nodes.map((_, i) => onSpiral(i + first, unit)) : [],
      radius:
        unit *
        (alone
          ? SPACING * (Math.sqrt(Math.max(0, count - 1 + first)) + 0.7)
          : // A mark for many stands beside this node.
            MARK * (spot.home ? 2 : 1)),
    }
  })
  for (const { url, country, place } of relays) {
    const center = country ? CENTERS[country] : undefined
    const at = place ? pointOf(place) : center && { x: center[0], y: center[1] }
    const behind = nodes.filter((node) => node.route?.relay === url)
    if (!at || behind.length === 0) continue
    clusters.push({
      key: url,
      relay: url,
      countries: country ? [country] : [],
      cities: place?.city ? [place.city] : [],
      nodes: behind,
      home: false,
      dots: [],
      radius: RELAY * unit,
      x: at.x,
      // Below the nodes of its place, not among them.
      y: at.y + unit,
    })
  }
  for (let round = 0; round < ROUNDS; round++) {
    let moved = false
    clusters.forEach((a, i) => {
      for (const b of clusters.slice(i + 1)) {
        const [dx, dy] = [b.x - a.x || 0.1 * unit, b.y - a.y]
        const distance = Math.hypot(dx, dy)
        const overlap = a.radius + b.radius + GAP * unit - distance
        if (overlap <= 0) continue
        moved = true
        const push = overlap / 2 / distance
        a.x -= dx * push
        a.y -= dy * push
        b.x += dx * push
        b.y += dy * push
      }
    })
    if (!moved) break
  }
  return clusters
}

/** The part of the map that is shown. */
export interface View extends Point {
  /** How much it is enlarged. */
  zoom: number
}

export const WHOLE: View = { x: 0, y: 0, zoom: 1 }
export const MOST_ZOOM = 24

/** The size marks and lines are drawn in, in the units of the map: enlarged 24 times, they are 2.6 times as large. */
export const unitOf = (zoom: number) => zoom ** -0.7

/** The view with another zoom, in which the point `at` of the map keeps its place. */
export function zoomed(view: View, factor: number, at: Point): View {
  const zoom = Math.min(MOST_ZOOM, Math.max(1, view.zoom * factor))
  const share = view.zoom / zoom
  return within({ zoom, x: at.x - (at.x - view.x) * share, y: at.y - (at.y - view.y) * share })
}

/** The view with another zoom and the point `at` of the map in its middle, as far as the map reaches. */
export function centered(view: View, factor: number, at: Point): View {
  const zoom = Math.min(MOST_ZOOM, Math.max(1, view.zoom * factor))
  return within({ zoom, x: at.x - map.width / zoom / 2, y: at.y - map.height / zoom / 2 })
}

/**
 * The view on the way between two others, from 0 to 1. The sizes grow evenly
 * to the eye, and a point that keeps its place in both keeps it all the way.
 */
export function between(from: View, to: View, share: number): View {
  const zoom = from.zoom * (to.zoom / from.zoom) ** share
  const moved =
    from.zoom === to.zoom ? share : (1 / from.zoom - 1 / zoom) / (1 / from.zoom - 1 / to.zoom)
  return {
    zoom,
    x: from.x + (to.x - from.x) * moved,
    y: from.y + (to.y - from.y) * moved,
  }
}

/** The view, moved so that it shows nothing beyond the map. */
export function within({ x, y, zoom }: View): View {
  const inside = (value: number, size: number) => Math.min(Math.max(0, value), size - size / zoom)
  return { zoom, x: inside(x, map.width), y: inside(y, map.height) }
}

/** Where the curve between two points is pulled to: to its left, so the two directions keep apart. */
function pull(from: Point, to: Point): Point {
  const bend = 0.18
  return {
    x: (from.x + to.x) / 2 + (to.y - from.y) * bend,
    y: (from.y + to.y) / 2 - (to.x - from.x) * bend,
  }
}

/** A curve between two points, as an SVG path. */
export function curve(from: Point, to: Point): string {
  const at = ({ x, y }: Point) => `${x.toFixed(2)} ${y.toFixed(2)}`
  return `M${at(from)}Q${at(pull(from, to))} ${at(to)}`
}

/** The point halfway along that curve. */
export function halfway(from: Point, to: Point): Point {
  const pulled = pull(from, to)
  return { x: (from.x + 2 * pulled.x + to.x) / 4, y: (from.y + 2 * pulled.y + to.y) / 4 }
}
