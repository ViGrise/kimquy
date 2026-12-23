export type SortValue = string | number | null | undefined

/** Orders two values of a column. A missing value comes last in both directions. */
export function compare(a: SortValue, b: SortValue, down: boolean): number {
  const missing = Number(a == null) - Number(b == null)
  if (missing !== 0) return missing
  if (a == null || b == null) return 0
  const order =
    typeof a === "string" || typeof b === "string"
      ? String(a).localeCompare(String(b), undefined, { numeric: true })
      : a - b
  return down ? -order : order
}
