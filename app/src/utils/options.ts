import type { Option, OptionKind, OptionValue } from "@/services/options/options.type"

const BINARY = [
  ["TiB", 2 ** 40],
  ["GiB", 2 ** 30],
  ["MiB", 2 ** 20],
  ["KiB", 2 ** 10],
] as const

/** A size in the largest binary unit it is a whole number of, as the node writes it. */
function writtenSize(bytes: number): string {
  for (const [unit, scale] of BINARY) {
    if (bytes >= scale && bytes % scale === 0) return `${bytes / scale} ${unit}`
  }
  return String(bytes)
}

/** An option's value as it is written in its field. */
export function written(value: OptionValue, kind: OptionKind): string {
  if (value === null) return ""
  if (Array.isArray(value)) return value.join("\n")
  if (kind === "size" && typeof value === "number") return writtenSize(value)
  return String(value)
}

/** What the person wrote, as a value of the option's kind. */
export function readValue(text: string, kind: OptionKind): OptionValue {
  const trimmed = text.trim()
  // One value per line, since a value may have commas of its own.
  if (kind === "list") return trimmed ? trimmed.split(/\s*\n\s*/) : []
  if (trimmed === "") return null
  if ((kind === "count" || kind === "seconds" || kind === "size") && /^\d+$/.test(trimmed)) {
    return Number(trimmed)
  }
  if (kind === "flag") return trimmed === "true"
  return trimmed
}

/** The values of an option of the kind `list`. */
export const listOf = (value: OptionValue | undefined): string[] =>
  Array.isArray(value) ? value : []

/** Whether a change of the option `name` runs in the mutation `set`. */
export const isChanging = (
  set: { isPending: boolean; variables?: { options: Record<string, OptionValue> } },
  name: string,
) => set.isPending && name in (set.variables?.options ?? {})

/** The group of an option, which is its table in the configuration file. */
export const groupOf = (name: string) => name.split(".")[0] ?? ""

/** Whether an option differs from its default. A file may set it to that. */
export const isChanged = (option: Option) =>
  option.origin !== "default" &&
  written(option.value, option.kind) !== written(option.default, option.kind)
