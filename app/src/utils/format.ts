import i18n, { AS_IS } from "@/i18n"
import { numberLocale } from "@/i18n/constant"

/** In the units disks are sold in, by the names the language has for them. */
function inUnits(bytes: number): string {
  const units = i18n.t("common.units").split(" ")
  let value = bytes
  let unit = 0
  while (value >= 999.5 && unit < units.length - 1) {
    value /= 1000
    unit += 1
  }
  const digits = unit === 0 || value >= 100 ? 0 : 1
  const text = value.toLocaleString(numberLocale(i18n.language), { maximumFractionDigits: digits })
  return `${text} ${units[unit]}`
}

/** Keeps the order of a number and its unit, or of the names in a path, where the text runs from right to left. */
export const leftToRight = (text: string) => (i18n.dir() === "rtl" ? `\u2066${text}\u2069` : text)

/** A size such as "128.4 GB". */
export const size = (bytes: number): string => leftToRight(inUnits(bytes))

/** A rate such as "6.2 MB/s"; a dash for nothing. */
export const rate = (bytes: number): string =>
  bytes > 0 ? leftToRight(i18n.t("common.rate", { size: inUnits(bytes), ...AS_IS })) : "–"

/** A time to wait such as "12 min". */
export function wait(seconds: number): string {
  if (seconds < 90) return i18n.t("common.wait.seconds", { count: Math.round(seconds) })
  if (seconds < 5400) return i18n.t("common.wait.minutes", { count: Math.round(seconds / 60) })
  if (seconds < 129_600) return i18n.t("common.wait.hours", { count: Math.round(seconds / 3600) })
  return i18n.t("common.wait.days", { count: Math.round(seconds / 86_400) })
}

/** A whole number with separators, as the page's language writes it. */
export const number = (n: number): string => n.toLocaleString(numberLocale(i18n.language))

/** A share such as "12%"; one that is short of the whole never shows as 100%. */
export const percent = (share: number): string =>
  Math.min(share, share < 1 ? 0.99 : 1).toLocaleString(numberLocale(i18n.language), {
    style: "percent",
  })

/** A time such as "14 min ago". */
export function ago(time: number, now = Date.now() / 1000): string {
  const seconds = Math.max(0, now - time)
  if (seconds < 60) return i18n.t("common.ago.now")
  if (seconds < 3600) return i18n.t("common.ago.minutes", { count: Math.floor(seconds / 60) })
  if (seconds < 86_400) return i18n.t("common.ago.hours", { count: Math.floor(seconds / 3600) })
  return i18n.t("common.ago.days", { count: Math.floor(seconds / 86_400) })
}

/** The name of a license id for people. */
export function license(id: string): string {
  const key = `common.license.${id}`
  return i18n.exists(key) ? i18n.t(key) : id
}

export function fileName(path: string): string {
  return path.split("/").pop() || path
}

/** The codes in a list that a person typed, with the commas of any language or with spaces. */
export const codesIn = (text: string): string[] => text.split(/[\s,，、،]+/).filter(Boolean)
