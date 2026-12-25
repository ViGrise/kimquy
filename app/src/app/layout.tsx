import { useEffect, useRef } from "react"
import { useTranslation } from "react-i18next"
import { Outlet } from "react-router"
import { DropToPublish } from "@/components/DropToPublish"
import { RestartNodeButton } from "@/components/RestartNodeButton"
import { UploadsPanel } from "@/components/UploadsPanel"
import { WindowButtons, windowFrame } from "@/components/WindowButtons"
import { Button, Icon, Loading, Note, Page, Spinner } from "@/components/ui"
import { useDesktopContextMenu } from "@/hooks/useDesktopContextMenu"
import { useStrayDrops } from "@/hooks/useFileDrop"
import { useNotices } from "@/hooks/useNotices"
import { Sidebar } from "@/layouts/Sidebar"
import { SignedOut } from "@/services/common/client"
import { useNodeState, useOverview, useStartNode, useStatusRounds } from "@/services/node/node.hook"
import { useGlobalStore } from "@/stores/useGlobalStore"
import SignedOutPage from "./signed-out"

/** The sidebar and the page, once the node answers; what the node does until then. */
export default function Layout() {
  const { t } = useTranslation()
  const state = useNodeState()
  const running = state.data?.node.state === "running"
  const overview = useOverview(running)
  const start = useStartNode()
  useStatusRounds(overview.data?.catalogs ?? [])
  useNotices(overview.data)
  useDesktopContextMenu()
  useStrayDrops()
  const frame = windowFrame()

  if (state.error instanceof SignedOut) return <SignedOutPage />

  let content
  if (state.data?.node.state === "failed") {
    content = (
      <Page title={t("layout.failed.title")}>
        <div className='max-w-2xl'>
          <Note tone='bad' title={state.data.node.reason}>
            <p>{t("layout.failed.text", { config: state.data.config })}</p>
            <div>
              <Button look='main' loading={start.isPending} onClick={() => start.mutate()}>
                {t("layout.failed.start")}
              </Button>
            </div>
          </Note>
        </div>
      </Page>
    )
  } else if (!state.data || !overview.data) {
    const trouble = state.error ?? overview.error
    content = (
      <Page title={trouble ? t("layout.noAnswer.title") : t("layout.starting.title")}>
        {trouble ? (
          <p className='text-muted'>{trouble.message}</p>
        ) : (
          <Loading text={t("layout.starting.text")} />
        )}
      </Page>
    )
  } else {
    content = (
      <div className='flex min-h-0 min-w-0 flex-1 flex-col'>
        {state.error ? (
          <NoAnswerBanner reason={state.error.message} />
        ) : (
          !running && <RestartBanner />
        )}
        <WaitingBanner running={running} />
        <Outlet />
        <UploadsPanel />
        <DropToPublish catalogs={overview.data.catalogs} />
      </div>
    )
  }

  return (
    <div className='flex h-dvh max-md:flex-col' data-frame={frame}>
      <WindowButtons frame={frame} />
      <Sidebar
        frame={frame}
        state={state.error ? undefined : state.data}
        overview={overview.data}
      />
      {content}
    </div>
  )
}

/** Shown over the pages while the node does not answer, which keep what they last showed. */
function NoAnswerBanner({ reason }: { reason: string }) {
  const { t } = useTranslation()
  return (
    <div
      role='alert'
      className='flex flex-wrap items-center gap-x-2 border-b border-bad bg-bad-soft px-page py-1.5 text-sm text-bad-ink'
    >
      <strong>{t("layout.noAnswer.title")}</strong>
      <span className='min-w-0 wrap-anywhere'>{reason}</span>
    </div>
  )
}

/** Shown over the pages while the node restarts, which keep what they last showed. */
function RestartBanner() {
  const { t } = useTranslation()
  return (
    <div
      role='status'
      className='flex items-center gap-2 border-b border-warn bg-warn-soft px-page py-1.5 text-sm text-warn-ink'
    >
      <Spinner size={12} />
      {t("layout.restarting")}
    </div>
  )
}

/** Names the options that wait until the node is restarted, with a button that restarts it. */
function WaitingBanner({ running }: { running: boolean }) {
  const { t } = useTranslation()
  const waiting = useGlobalStore((s) => s.waitingForRestart)
  const clear = useGlobalStore((s) => s.clearWaiting)
  // A node that went away and came back read its configuration file again.
  const wasRunning = useRef(running)
  useEffect(() => {
    if (running && !wasRunning.current) clear()
    wasRunning.current = running
  }, [running, clear])
  if (waiting.length === 0) return null
  return (
    <div
      role='status'
      className='flex items-center gap-2 border-b border-warn bg-warn-soft px-page py-1.5 text-sm text-warn-ink'
    >
      <Icon name='restart' size={14} />
      <span className='min-w-0 flex-1'>{t("layout.waiting", { options: waiting.join(", ") })}</span>
      <RestartNodeButton />
      <button type='button' onClick={clear} className='min-h-6 px-2 font-semibold underline'>
        {t("common.dismiss")}
      </button>
    </div>
  )
}
