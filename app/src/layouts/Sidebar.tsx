import { twMerge } from "tailwind-merge"
import { useTranslation } from "react-i18next"
import { NavLink, matchPath, useLocation } from "react-router"
import { NodeSwitcher } from "@/components/NodeSwitcher"
import type { WindowFrame } from "@/components/WindowButtons"
import { Icon, Mark } from "@/components/ui"
import { NAV, ROUTER } from "@/config/router"
import { useCopy } from "@/hooks/useCopy"
import type { AppState, Overview } from "@/services/node/node.type"
import { useTerminal } from "@/services/terminal/terminal.hook"
import { useTransfers } from "@/services/transfers/transfers.hook"
import { number } from "@/utils/format"

const DOTS = {
  running: "bg-[#6bc58a]",
  failed: "bg-bad",
  starting: "bg-warn",
}

export function Sidebar({
  frame,
  state,
  overview,
}: {
  frame: WindowFrame
  state: AppState | undefined
  overview: Overview | undefined
}) {
  const { t } = useTranslation()
  const { pathname } = useLocation()
  const copy = useCopy()
  const node = state?.node
  const online = node?.state === "running"
  const invite = overview?.invite
  const text = !node
    ? t("layout.state.looking")
    : online
      ? t("layout.state.running")
      : node.state === "starting"
        ? t("layout.state.starting")
        : t("layout.state.stopped")
  const transfers = useTransfers({ live: false, enabled: online })
  const terminal = useTerminal(online)
  const current = NAV.find((item) =>
    [item.to, ...(item.also ?? [])].some((route) => matchPath(route, pathname)),
  )
  return (
    <aside
      data-tauri-drag-region={frame === "native" ? undefined : true}
      className='flex w-46 shrink-0 flex-col gap-4 overflow-y-auto bg-forest-950 pt-4 text-[#d7e4d9] max-md:w-full max-md:flex-row max-md:items-center max-md:gap-1.5 max-md:overflow-visible max-md:px-page max-md:py-1.5'
    >
      <div className='flex items-center gap-2.5 px-3 max-md:px-0'>
        <Mark />
        <strong className='font-display text-xl font-bold tracking-[-0.4px] text-[#f2f7f2] max-md:hidden'>
          kimquy
        </strong>
      </div>
      <NodeSwitcher />
      <nav
        aria-label={t("layout.nav.label")}
        className='flex flex-col max-md:min-w-0 max-md:flex-1 max-md:flex-row max-md:overflow-x-auto'
      >
        {NAV.filter((item) => !item.terminal || terminal.data?.enabled).map((item) => {
          const shown = item === current
          return (
            <NavLink
              key={item.to}
              to={item.to}
              aria-current={shown ? "page" : undefined}
              className={twMerge(
                "flex min-h-[max(32px,var(--spacing-control))] items-center gap-2.5 border-s-3 px-3 font-medium",
                "max-md:h-10 max-md:min-h-0 max-md:min-w-fit max-md:flex-1 max-md:flex-col max-md:justify-center max-md:gap-0.5 max-md:border-s-0 max-md:px-0.5",
                shown
                  ? "border-mint-200 bg-forest-750 text-white"
                  : "border-transparent text-[#c6d6ca] hover:bg-forest-850",
              )}
            >
              <span className={shown ? "text-mint-200" : "text-[#9eb8a5]"}>
                <Icon name={item.icon} />
              </span>
              <span className='max-md:text-[9.5px] max-md:leading-none max-md:tracking-tight'>
                {t(item.name)}
              </span>
              {item.to === ROUTER.TRANSFERS && !!transfers.data?.length && (
                <span className='ms-auto text-xs font-semibold text-mint-200 tabular-nums max-md:hidden'>
                  {number(transfers.data.length)}
                </span>
              )}
            </NavLink>
          )
        })}
      </nav>
      <div className='mt-auto flex flex-col gap-1.5 border-t border-forest-700 p-3 text-sm max-md:hidden'>
        <div className='flex items-center gap-2'>
          <span
            className={twMerge(
              "size-2",
              DOTS[node?.state ?? "starting"],
              node?.state === "starting" && "animate-pulse motion-reduce:animate-none",
            )}
          />
          <strong className='font-semibold text-[#f2f7f2]'>{text}</strong>
        </div>
        {online && overview && (
          <span className='text-[#b9cdbe]'>
            {overview.contacts === 0
              ? t("layout.state.noContacts")
              : t("layout.state.contacts", { count: overview.contacts })}
          </span>
        )}
        {invite && (
          <button
            type='button'
            onClick={() => copy(invite, t("layout.invite.copied"))}
            className='mt-1 min-h-control border border-[#5f7d67] font-semibold text-[#e3eee5] hover:bg-forest-750'
          >
            {t("layout.invite.copy")}
          </button>
        )}
      </div>
    </aside>
  )
}
