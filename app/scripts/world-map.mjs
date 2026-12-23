// Writes src/assets/world-map.json: an SVG path for each country, by ISO
// 3166-1 alpha-2 code, from the Natural Earth 1:110m countries of
// world-atlas, and the middle of its largest part, also for countries too
// small for that map, from the 1:50m ones, and how a longitude and a latitude
// become a point of the map. The interface draws the map from it without a map library
// or a tile server. Run with `yarn world-map` after a change of the packages.
import { readFileSync, writeFileSync } from "node:fs"
import { createRequire } from "node:module"
import { geoArea, geoCentroid, geoEqualEarth, geoPath } from "d3-geo"
import countries from "i18n-iso-countries"
import { feature } from "topojson-client"

const require = createRequire(import.meta.url)
const WIDTH = 960
const HEIGHT = 470

const topology = JSON.parse(readFileSync(require.resolve("world-atlas/countries-110m.json"), "utf8"))
const world = feature(topology, topology.objects.countries)
// Antarctica takes much room and holds no node.
world.features = world.features.filter((f) => f.id !== "010")
const projection = geoEqualEarth().fitSize([WIDTH, HEIGHT], world)
const path = geoPath(projection)
const round = (d) => d.replace(/\d+\.\d+/g, (n) => String(Math.round(Number(n) * 10) / 10))

const paths = {}
for (const country of world.features) {
  const code = country.id && countries.numericToAlpha2(country.id)
  const d = path(country)
  if (!code || !d) continue
  paths[code] = (paths[code] ?? "") + round(d)
}

const detailed = JSON.parse(readFileSync(require.resolve("world-atlas/countries-50m.json"), "utf8"))
const centers = {}
for (const country of feature(detailed, detailed.objects.countries).features) {
  const code = country.id && countries.numericToAlpha2(country.id)
  if (!code || !country.geometry) continue
  const { type, coordinates } = country.geometry
  const parts = (type === "Polygon" ? [coordinates] : coordinates).map((part) => ({
    type: "Polygon",
    coordinates: part,
  }))
  const largest = parts.reduce((a, b) => (geoArea(b) > geoArea(a) ? b : a))
  const center = projection(geoCentroid(largest))
  if (center && !centers[code]) centers[code] = center.map(Math.round)
}
writeFileSync(
  new URL("../src/assets/world-map.json", import.meta.url),
  `${JSON.stringify({ width: WIDTH, height: HEIGHT, scale: projection.scale(), translate: projection.translate(), countries: paths, centers })}\n`,
)
console.log(`${Object.keys(paths).length} countries, ${Object.keys(centers).length} centers`)
