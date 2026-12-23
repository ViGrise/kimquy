import type { ScreenKey } from "./terminal.constant"

const ARROWS: Partial<Record<ScreenKey, string>> = { up: "A", down: "B", right: "C", left: "D" }

/** What a key sends. A program that takes the whole screen may ask for other codes of the arrows. */
export function codeOf(key: ScreenKey, application: boolean): string {
  if (key === "escape") return "\x1b"
  if (key === "tab") return "\t"
  return `\x1b${application ? "O" : "["}${ARROWS[key]}`
}

/** What `typed` sends while Ctrl is held; several characters at once stay as they are. */
export function withControl(typed: string): string {
  if (typed === " ") return "\0"
  if (typed === "?") return "\x7f"
  return /^[@-_a-z]$/.test(typed)
    ? String.fromCharCode(typed.toUpperCase().charCodeAt(0) & 0x1f)
    : typed
}

/** The letter of a key, on keyboards of other scripts the one at its place. */
export function letterOf({ key, code }: Pick<KeyboardEvent, "key" | "code">): string {
  return /^[a-z]$/i.test(key) ? key.toLowerCase() : code.replace(/^Key/, "").toLowerCase()
}
