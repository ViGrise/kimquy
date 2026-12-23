import map from "@/assets/world-map.json"
import type { MapNode } from "@/services/node/node.type"

export interface Point {
  x: number
  y: number
}

/** The nodes of a country, each a dot, or one mark for all when they are many. */
export interface Cluster extends Point {
  country: string
  nodes: MapNode[]
  /** Whether this node is in it, at its middle. */
  home: boolean
  /** Where each node is drawn; empty when one mark stands for all. */
  dots: Point[]
  radius: number
}

const CENTERS = map.centers as unknown as Record<string, [number, number]>

/** Most nodes of a country that are drawn one by one. */
const DOTS = 7
/** Between the middles of two dots. */
const SPACING = 7
const MARK = 11
/** Between two clusters. */
const GAP = 3
const ROUNDS = 40

/** A place near the middle for the dot number `n`, on a spiral that fills evenly. */
function onSpiral(n: number): Point {
  const angle = n * 2.4
  const distance = SPACING * Math.sqrt(n)
  return { x: Math.cos(angle) * distance, y: Math.sin(angle) * distance }
}

/** Places nodes by country, and moves the countries apart where their nodes would overlap. */
export function clustersOf(nodes: MapNode[], home: string | null): Cluster[] {
  const byCountry = new Map<string, MapNode[]>(home ? [[home, []]] : [])
  for (const node of nodes) {
    if (!node.country) continue
    const members = byCountry.get(node.country)
    if (members) members.push(node)
    else byCountry.set(node.country, [node])
  }
  const clusters: Cluster[] = []
  for (const [country, members] of byCountry) {
    const center = CENTERS[country]
    if (!center) continue
    const isHome = country === home
    // The middle is kept for this node.
    const first = isHome ? 1 : 0
    const alone = members.length <= DOTS
    // A mark for many stands beside this node.
    const dots = alone ? members.map((_, i) => onSpiral(i + first)) : []
    clusters.push({
      country,
      nodes: members,
      home: isHome,
      dots,
      radius: alone
        ? SPACING * (Math.sqrt(Math.max(0, members.length - 1 + first)) + 0.7)
        : MARK * (isHome ? 2 : 1),
      x: center[0],
      y: center[1],
    })
  }
  for (let round = 0; round < ROUNDS; round++) {
    let moved = false
    clusters.forEach((a, i) => {
      for (const b of clusters.slice(i + 1)) {
        const [dx, dy] = [b.x - a.x || 0.1, b.y - a.y]
        const distance = Math.hypot(dx, dy)
        const overlap = a.radius + b.radius + GAP - distance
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

/** A curve between two points that bends to its left, so the two directions keep apart. */
export function curve(from: Point, to: Point): string {
  const [dx, dy] = [to.x - from.x, to.y - from.y]
  const bend = 0.18
  const middle = { x: (from.x + to.x) / 2 + dy * bend, y: (from.y + to.y) / 2 - dx * bend }
  const at = ({ x, y }: Point) => `${x.toFixed(1)} ${y.toFixed(1)}`
  return `M${at(from)}Q${at(middle)} ${at(to)}`
}
