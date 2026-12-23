import type { ITheme } from "@xterm/xterm"

/** What turns the terminal on: a line of a table that a file with `web.listen` has already. */
export const TABLE = "[web]"
export const SETTING = "terminal = true"

/** The sixteen colors that programs ask for by number, in the tones of the app. */
export const ANSI: Record<"light" | "dark", ITheme> = {
  light: {
    black: "#1b3929",
    red: "#a83a33",
    green: "#2b6b43",
    yellow: "#8a5f14",
    blue: "#33618a",
    magenta: "#7a5596",
    cyan: "#1f6f73",
    white: "#c9d8cc",
    brightBlack: "#5a6a5f",
    brightRed: "#c0453d",
    brightGreen: "#38824f",
    brightYellow: "#9c6d1b",
    brightBlue: "#3f74a3",
    brightMagenta: "#8c66a9",
    brightCyan: "#29838a",
    brightWhite: "#f3f6f3",
  },
  dark: {
    black: "#2b3a31",
    red: "#e2908a",
    green: "#8fd0a6",
    yellow: "#e2b566",
    blue: "#8db6da",
    magenta: "#c4a6de",
    cyan: "#83cbcb",
    white: "#d3ded6",
    brightBlack: "#8ba094",
    brightRed: "#f0aca7",
    brightGreen: "#b4e5c5",
    brightYellow: "#f0cd8b",
    brightBlue: "#aecdea",
    brightMagenta: "#d8c1ec",
    brightCyan: "#a6e0e0",
    brightWhite: "#f2f7f2",
  },
}

/** Keys that the keyboard of a phone lacks. */
export type ScreenKey = "escape" | "tab" | "left" | "up" | "down" | "right"
