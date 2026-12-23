import { FitAddon } from "@xterm/addon-fit"
import { Terminal } from "@xterm/xterm"
import "@xterm/xterm/css/xterm.css"
import { type RefObject, useEffect, useRef, useState } from "react"
import toast from "react-hot-toast"
import { useTranslation } from "react-i18next"
import { Button, Icon, Spinner } from "@/components/ui"
import { useCopy } from "@/hooks/useCopy"
import { openShell } from "@/services/terminal/terminal.service"
import type { ShellEnd } from "@/services/terminal/terminal.type"
import { codeOf, letterOf, withControl } from "../keys"
import { ANSI, type ScreenKey } from "../terminal.constant"

/** The keys with what stands on them. */
const KEYS: [ScreenKey, string][] = [
  ["escape", "Esc"],
  ["tab", "Tab"],
  ["left", "←"],
  ["up", "↑"],
  ["down", "↓"],
  ["right", "→"],
]

const isApple = () => /Mac|iP(hone|ad|od)/.test(navigator.platform)

/** The colors of the app, as its theme has them. */
function colors() {
  const root = document.documentElement
  const style = getComputedStyle(root)
  const of = (name: string) => style.getPropertyValue(`--color-${name}`).trim()
  return {
    ...ANSI[root.dataset.theme === "dark" ? "dark" : "light"],
    background: of("surface"),
    foreground: of("ink"),
    cursor: of("accent"),
    cursorAccent: of("surface"),
    selectionBackground: `${of("forest-500")}66`,
  }
}

/** What the terminal shows, with the lines that it broke joined again. */
function screenOf({ buffer: { active }, rows }: Terminal): string {
  let text = ""
  for (let at = active.viewportY; at < active.viewportY + rows; at++) {
    const line = active.getLine(at)
    if (at > active.viewportY && !line?.isWrapped) text += "\n"
    text += line?.translateToString(!active.getLine(at + 1)?.isWrapped) ?? ""
  }
  return text.trimEnd()
}

/** Has `fit` called when the box changes, and keeps the box above a keyboard on the screen. */
function followSize(box: HTMLElement, fit: () => void): () => void {
  const observer = new ResizeObserver(fit)
  observer.observe(box)
  const screen = window.visualViewport
  const lift = () => {
    if (!screen) return
    const top = box.getBoundingClientRect().top
    box.style.maxHeight = `${Math.max(120, screen.offsetTop + screen.height - top)}px`
  }
  screen?.addEventListener("resize", lift)
  return () => {
    observer.disconnect()
    screen?.removeEventListener("resize", lift)
  }
}

/** A shell of the node's machine, from its token to its end. The last output stays after that. */
export default function ShellView({
  connect,
  token,
  over,
  leave,
}: {
  connect: () => WebSocket
  /** The access token, which is dropped once the node answered. */
  token: RefObject<string>
  over: (end: ShellEnd) => void
  /** Ends the shell at the person's wish. */
  leave: () => void
}) {
  const { t } = useTranslation()
  const copy = useCopy()
  const box = useRef<HTMLDivElement>(null)
  const closing = useRef<HTMLButtonElement>(null)
  const terminal = useRef<Terminal>(null)
  const [shell, setShell] = useState<string>()
  const [ended, setEnded] = useState(false)
  const [selected, setSelected] = useState(false)
  const [control, setControl] = useState(false)
  const held = useRef(false)
  const hold = (on: boolean) => {
    held.current = on
    setControl(on)
  }
  const take = (text: string) => copy(text, t("terminal.copied"))
  // The terminal outlives a change of what these say or do.
  const latest = useRef({ over, take, hold })
  useEffect(() => {
    latest.current = { over, take, hold }
  })

  useEffect(() => {
    const shown = box.current
    if (!shown) return
    const term = new Terminal({
      cursorBlink: !window.matchMedia("(prefers-reduced-motion: reduce)").matches,
      fontFamily: 'ui-monospace, "SF Mono", Menlo, Consolas, "DejaVu Sans Mono", monospace',
      fontSize: 13,
      minimumContrastRatio: 4.5,
      scrollback: 5000,
      theme: colors(),
    })
    const fitting = new FitAddon()
    term.loadAddon(fitting)
    term.open(shown)
    fitting.fit()
    terminal.current = term

    const size = () => ({ columns: term.cols, rows: term.rows })
    const socket = connect()
    // A browser may keep a page that was left, with its connections, to show it again.
    const hide = () => socket.close()
    window.addEventListener("pagehide", hide)
    const running = openShell(socket, token.current, size(), {
      started: (name) => {
        token.current = ""
        setShell(name)
        term.focus()
      },
      output: (bytes, shown) => term.write(bytes, shown),
      over: (end) => {
        token.current = ""
        term.options.disableStdin = true
        term.options.cursorBlink = false
        setEnded(true)
        latest.current.over(end)
      },
    })
    term.onData((text) => {
      running.input(held.current ? withControl(text) : text)
      if (held.current) latest.current.hold(false)
    })
    term.onBinary(running.bytes)
    term.onResize(() => running.resize(size()))
    term.onSelectionChange(() => setSelected(term.hasSelection()))
    term.attachCustomKeyEventHandler((event) => {
      if (event.type !== "keydown" || !event.ctrlKey || event.altKey || event.metaKey) return true
      const letter = letterOf(event)
      if (event.shiftKey && letter === "l") {
        event.preventDefault()
        closing.current?.focus()
        return false
      }
      if (letter === "c" && (event.shiftKey || (term.hasSelection() && !isApple()))) {
        event.preventDefault()
        if (term.hasSelection()) void latest.current.take(term.getSelection())
        term.clearSelection()
        return false
      }
      // The browser pastes with this key when the terminal leaves it alone.
      return !(event.shiftKey && letter === "v")
    })
    const stopSize = followSize(shown, () => {
      if (shown.clientWidth > 0 && shown.clientHeight > 0) fitting.fit()
    })
    const theme = new MutationObserver(() => {
      term.options.theme = colors()
    })
    theme.observe(document.documentElement, { attributeFilter: ["data-theme"] })
    return () => {
      stopSize()
      theme.disconnect()
      window.removeEventListener("pagehide", hide)
      running.close()
      term.dispose()
    }
  }, [connect, token])

  // The name of the field that takes the keys follows the language.
  useEffect(() => {
    terminal.current?.textarea?.setAttribute("aria-label", t("terminal.input"))
  }, [t])

  const press = (key: ScreenKey) => {
    const term = terminal.current
    term?.input(codeOf(key, term.modes.applicationCursorKeysMode))
  }
  const paste = async () => {
    try {
      terminal.current?.paste(await navigator.clipboard.readText())
      terminal.current?.focus()
    } catch {
      toast.error(t("terminal.pasteFailed"))
    }
  }
  const keyLook = "min-w-10 px-2"

  return (
    <section
      aria-label={t("terminal.title")}
      className='flex min-h-0 flex-1 flex-col border border-line bg-surface'
    >
      <div className='flex flex-wrap items-center gap-1.5 border-b border-line px-2 py-1.5'>
        <span role='status' className='flex min-w-0 flex-1 items-center gap-2 text-sm'>
          {shell ? (
            <code className='truncate'>{shell}</code>
          ) : (
            <>
              <Spinner size={12} />
              {t("terminal.opening")}
            </>
          )}
        </span>
        <Button
          onClick={() => {
            const term = terminal.current
            if (term) void take(selected ? term.getSelection() : screenOf(term))
          }}
        >
          {selected ? t("terminal.copySelection") : t("terminal.copyScreen")}
        </Button>
        {!ended && "clipboard" in navigator && (
          <Button disabled={!shell} onClick={paste}>
            {t("terminal.paste")}
          </Button>
        )}
        {!ended && (
          <button
            ref={closing}
            type='button'
            onClick={leave}
            className='inline-flex min-h-control items-center gap-1.5 border border-bad bg-surface px-3 text-sm font-semibold text-bad-ink hover:bg-bad-soft'
          >
            <Icon name='close' size={14} />
            {t("terminal.end")}
          </button>
        )}
      </div>
      {/* Programs lay out their text from left to right in every language. */}
      <div dir='ltr' className='field min-h-0 flex-1 border border-transparent p-2'>
        <div ref={box} className='h-full overflow-hidden' />
      </div>
      {!ended && (
        <div
          role='toolbar'
          aria-label={t("terminal.keys")}
          dir='ltr'
          className='hidden flex-wrap gap-1 border-t border-line p-1.5 pointer-coarse:flex'
          // The keyboard on the screen stays while the terminal keeps the focus.
          onPointerDown={(event) => event.preventDefault()}
        >
          {KEYS.map(([key, name]) => (
            <Button
              key={key}
              className={keyLook}
              aria-label={key === "escape" || key === "tab" ? undefined : t(`terminal.key.${key}`)}
              onClick={() => press(key)}
            >
              {name}
            </Button>
          ))}
          <Button
            look={control ? "main" : "plain"}
            className={keyLook}
            aria-pressed={control}
            onClick={() => hold(!control)}
          >
            Ctrl
          </Button>
        </div>
      )}
      <p className='border-t border-line px-2 py-1 text-xs text-muted pointer-coarse:hidden'>
        {t("terminal.hint")} {!isApple() && t("terminal.hint.copy")}
      </p>
    </section>
  )
}
