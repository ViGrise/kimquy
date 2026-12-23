import { Suspense, lazy, useEffect, useRef, useState } from "react"
import { useTranslation } from "react-i18next"
import { Navigate } from "react-router"
import { LeaveGuard } from "@/components/LeaveGuard"
import {
  ActionButton,
  Button,
  Loading,
  Note,
  Page,
  Panel,
  PanelTitle,
  Problem,
} from "@/components/ui"
import { ROUTER } from "@/config/router"
import { useClient } from "@/providers/ClientProvider"
import { useTerminal } from "@/services/terminal/terminal.hook"
import type { ShellEnd } from "@/services/terminal/terminal.type"
import { AskToken } from "./components/AskToken"
import { TurnedOff } from "./components/TurnedOff"

const loadShell = () => import("./components/ShellView")
const ShellView = lazy(loadShell)

/** A shell of the node's machine, for people who have the access token at hand. */
export default function TerminalPage() {
  const { t } = useTranslation()
  const { terminal: way } = useClient()
  const terminal = useTerminal()
  const token = useRef("")
  // Each shell gets a view of its own.
  const [shown, setShown] = useState<number>()
  const [end, setEnd] = useState<ShellEnd>()
  const enabled = terminal.data?.enabled === true
  useEffect(() => {
    // The form is quicker to fill than the terminal is to load.
    if (enabled && way && "connect" in way) void loadShell().catch(() => {})
  }, [enabled, way])

  if (!way) return <Navigate to={ROUTER.OVERVIEW} replace />

  const open = (typed: string) => {
    token.current = typed
    setEnd(undefined)
    setShown((last = 0) => last + 1)
  }
  const again = () => {
    setEnd(undefined)
    setShown(undefined)
  }
  const over = (how: ShellEnd) => {
    setEnd(how)
    // Without output there is nothing to keep in sight.
    if (how.how === "refused" || (how.how === "broken" && !how.started)) setShown(undefined)
  }

  if (shown !== undefined && "connect" in way) {
    return (
      <Page title={t("terminal.title")} fill>
        <LeaveGuard
          active={!end}
          title={t("terminal.leave.title")}
          text={t("terminal.leave.text")}
          leave={t("terminal.leave.leave")}
          stay={t("terminal.leave.stay")}
        />
        {end && (
          <Note
            tone={end.how === "broken" ? "bad" : "good"}
            title={
              end.how === "broken"
                ? t("terminal.broken.title")
                : end.how === "ended" && end.code !== null
                  ? t("terminal.ended.code", { code: end.code })
                  : t("terminal.ended.title")
            }
          >
            {end.how === "broken" && <p>{t("terminal.broken.text")}</p>}
            <div>
              <Button look='main' onClick={again}>
                {t("terminal.again")}
              </Button>
            </div>
          </Note>
        )}
        <div className='flex min-h-0 flex-1 flex-col pb-5 max-md:pb-3'>
          <Suspense fallback={<Loading text={t("terminal.opening")} />}>
            <ShellView key={shown} connect={way.connect} token={token} over={over} leave={again} />
          </Suspense>
        </div>
      </Page>
    )
  }

  let problem: string | undefined
  if (end?.how === "refused") {
    problem =
      end.reason === "failed"
        ? t("terminal.refused.failed", { reason: end.error })
        : t(`terminal.refused.${end.reason}`)
  } else if (end?.how === "broken") {
    problem = t("terminal.refused.noAnswer")
  }

  return (
    <Page title={t("terminal.title")} note={t("terminal.note")}>
      {terminal.isPending && <Loading text={t("terminal.opening")} />}
      {terminal.error && <Problem>{terminal.error.message}</Problem>}
      {terminal.data && !enabled && <TurnedOff config={terminal.data.config} />}
      {enabled && "connect" in way && <AskToken open={open} problem={problem} />}
      {enabled && "browse" in way && (
        <Panel>
          <PanelTitle>{t("terminal.browser.title")}</PanelTitle>
          <div className='flex max-w-2xl flex-col items-start gap-2'>
            <p>{t("terminal.browser.text")}</p>
            <ActionButton look='main' action={way.browse}>
              {t("terminal.browser.open")}
            </ActionButton>
          </div>
        </Panel>
      )}
    </Page>
  )
}
