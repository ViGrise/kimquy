import { twMerge } from "tailwind-merge"
import { type KeyboardEvent, useEffect, useId, useState } from "react"
import { useTranslation } from "react-i18next"
import { useNavigate, useParams } from "react-router"
import { RestartNodeButton } from "@/components/RestartNodeButton"
import { Field, Loading, Page, Panel, Problem, Segmented } from "@/components/ui"
import { ROUTER, settingsPath } from "@/config/router"
import { useOptions } from "@/services/options/options.hook"
import { useLayoutStore } from "@/stores/useLayoutStore"
import { groupOf } from "@/utils/options"
import { FileEditor } from "./components/FileEditor"
import { General } from "./components/General"
import { Keys } from "./components/Keys"
import { OptionGroups, OptionTab } from "./components/OptionList"
import { sectionId } from "./components/Section"
import { UnsavedGuard } from "./components/UnsavedGuard"
import { TABS, type OptionTab as TabName } from "./settings.constant"

/** The tabs before those of the options. */
const GENERAL = "general"
const KEYS = "keys"
/** The address of the configuration file as text. */
const FILE = "file"

const OPTION_TABS = Object.keys(TABS) as TabName[]
const NAMED: readonly string[] = Object.values(TABS).flat()

/** The groups a tab shows, of those the node has. */
const groupsOf = (tab: TabName, known: string[]): string[] => [
  ...TABS[tab].filter((group) => known.includes(group)),
  ...(tab === "upkeep" ? known.filter((group) => !NAMED.includes(group)) : []),
]

/** The tab an address names, which may name a group of options in it. */
function tabOf(place: string): string {
  if ([GENERAL, KEYS, ...OPTION_TABS].includes(place)) return place
  const holds = (tab: TabName) => (TABS[tab] as readonly string[]).includes(place)
  return OPTION_TABS.find(holds) ?? GENERAL
}

export default function SettingsPage() {
  const { t } = useTranslation()
  const options = useOptions()
  const [words, setWords] = useState("")
  const { tab: place = GENERAL } = useParams()
  const mode = place === FILE ? "file" : "options"
  // The tab to come back to from the file.
  const [last, setLast] = useState(GENERAL)
  const navigate = useNavigate()
  const setTab = (tab: string) =>
    navigate(tab === GENERAL ? ROUTER.SETTINGS : settingsPath(tab), { replace: true })
  const setMode = (next: "options" | "file") => {
    if (next === "options") return setTab(last)
    setLast(active)
    setTab(FILE)
  }
  const tabs = [GENERAL, KEYS, ...OPTION_TABS]
  const active = tabOf(place)
  const optionTab = OPTION_TABS.find((tab) => tab === active)
  const all = options.data ?? []
  const known = [...new Set(all.map((o) => groupOf(o.name)))]
  const query = words.trim().toLowerCase()
  const found = query
    ? all.filter((o) => `${o.name} ${o.about ?? ""}`.toLowerCase().includes(query))
    : []
  const tabsId = useId()

  const loaded = !!options.data
  useEffect(() => {
    if (!loaded || place === active || place === FILE) return
    const { settingsOpen, change } = useLayoutStore.getState()
    if (settingsOpen[place] === false) change({ settingsOpen: { ...settingsOpen, [place]: true } })
    document.getElementById(sectionId(place))?.scrollIntoView?.({ block: "start" })
  }, [loaded, place, active])

  const moveTab = (event: KeyboardEvent<HTMLButtonElement>) => {
    const step = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0
    if (!step) return
    event.preventDefault()
    const next = tabs[(tabs.indexOf(active) + step + tabs.length) % tabs.length]
    if (!next) return
    setTab(next)
    document.getElementById(`${tabsId}-${next}`)?.focus()
  }

  return (
    <Page
      title={t("settings.title")}
      note={t("settings.note")}
      actions={
        <>
          <RestartNodeButton />
          <Segmented
            label={t("settings.edit")}
            value={mode}
            options={[
              ["options", t("settings.mode.options")],
              ["file", t("settings.mode.file")],
            ]}
            change={setMode}
          />
        </>
      }
    >
      <UnsavedGuard />
      {mode === "file" ? (
        <FileEditor />
      ) : (
        <Panel>
          <div className='mb-3 max-w-sm'>
            <Field
              label={t("settings.find")}
              type='search'
              placeholder={t("settings.findPlaceholder")}
              value={words}
              onChange={(e) => setWords(e.target.value)}
            />
          </div>
          {options.isPending && <Loading text={t("common.loadingSettings")} />}
          {options.error && <Problem>{options.error.message}</Problem>}
          {!query && (
            <div
              role='tablist'
              aria-label={t("settings.groupsLabel")}
              className='mb-3 flex flex-wrap border-b border-line'
            >
              {tabs.map((tab) => (
                <button
                  key={tab}
                  id={`${tabsId}-${tab}`}
                  type='button'
                  role='tab'
                  aria-selected={tab === active}
                  aria-controls={`${tabsId}-panel`}
                  tabIndex={tab === active ? 0 : -1}
                  onClick={() => setTab(tab)}
                  onKeyDown={moveTab}
                  className={twMerge(
                    "-mb-px shrink-0 border-b-2 px-3 py-2 text-sm font-semibold whitespace-nowrap",
                    tab === active
                      ? "border-accent text-ink"
                      : "border-transparent text-muted hover:text-ink",
                  )}
                >
                  {t(`settings.tabs.${tab}`)}
                </button>
              ))}
            </div>
          )}
          {options.data && query && found.length === 0 && (
            <p className='text-muted'>{t("settings.noMatch", { words })}</p>
          )}
          <div
            id={`${tabsId}-panel`}
            {...(query ? {} : { role: "tabpanel", "aria-labelledby": `${tabsId}-${active}` })}
          >
            {!query && active === GENERAL && <General />}
            {!query && active === KEYS && <Keys />}
            {!query && optionTab && options.data && (
              <OptionTab
                key={optionTab}
                name={optionTab}
                groups={groupsOf(optionTab, known)}
                options={all}
              />
            )}
            {query && (
              <OptionGroups
                groups={OPTION_TABS.flatMap((tab) => groupsOf(tab, known))}
                options={found}
                fixed
              />
            )}
          </div>
        </Panel>
      )}
    </Page>
  )
}
