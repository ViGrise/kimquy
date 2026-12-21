import { twMerge } from "tailwind-merge"
import map from "@/assets/world-map.json"

/** Fill of a country by its share of the largest count, from none to most. */
const SHADES = ["#e3ebe4", "#b4e5c5", "#9ecbaa", "#4b9970", "#2b6b43", "#1d4b32"]

const shade = (count: number, most: number) =>
  count === 0 ? SHADES[0] : SHADES[Math.max(1, Math.ceil((count / most) * (SHADES.length - 1)))]

/** A map of the world with each country shaded by `counts`, keyed by ISO 3166-1 alpha-2 code. */
export function WorldMap({
  counts,
  label,
  describe,
  className,
}: {
  counts: Record<string, number>
  label: string
  /** The tooltip of a country. */
  describe: (country: string, count: number) => string
  className?: string
}) {
  const most = Math.max(1, ...Object.values(counts))
  return (
    <svg
      role='img'
      aria-label={label}
      viewBox={`0 0 ${map.width} ${map.height}`}
      className={twMerge("block h-auto w-full", className)}
    >
      {Object.entries(map.countries as Record<string, string>).map(([country, d]) => {
        const count = counts[country] ?? 0
        return (
          <path
            key={country}
            d={d}
            fill={shade(count, most)}
            stroke='#ffffff'
            strokeWidth={0.5}
            className={count > 0 ? "hover:opacity-80" : undefined}
          >
            <title>{describe(country, count)}</title>
          </path>
        )
      })}
    </svg>
  )
}
