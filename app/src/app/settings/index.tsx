import { twMerge } from "tailwind-merge"
import { type KeyboardEvent, useId, useState } from "react"
import { useTranslation } from "react-i18next"
import { useNavigate, useParams } from "react-router"
import { RestartNodeButton } from "@/components/RestartNodeButton"
import { Field, Loading, Page, Panel, Problem, Segmented } from "@/components/ui"
import { ROUTER, settingsPath } from "@/config/router"
import { useOptions } from "@/services/options/options.hook"
import { FileEditor } from "./components/FileEditor"
import { General } from "./components/General"
import { Keys } from "./components/Keys"
import { OptionRow } from "./components/OptionRow"
import { GROUPS } from "./settings.constant"

/** The tabs before the groups of options. */
const GENERAL = "general"
const KEYS = "keys"

const groupOf = (name: string) => name.split(".")[0] ?? ""
const order = (group: string) => {
  const place = (GROUPS as readonly string[]).indexOf(group)
  return place === -1 ? GROUPS.length : place
}

export default function SettingsPage() {
  const { t, i18n } = useTranslation()
  const options = useOptions()
  const [words, setWords] = useState("")
  const [mode, setMode] = useState<"options" | "file">("options")
  const all = options.data ?? []
  const groups = [
    GENERAL,
    KEYS,
    ...[...new Set(all.map((o) => groupOf(o.name)))].sort((a, b) => order(a) - order(b)),
  ]
  const { tab = GENERAL } = useParams()
  const navigate = useNavigate()
  const setTab = (group: string) =>
    navigate(group === GENERAL ? ROUTER.SETTINGS : settingsPath(group), { replace: true })
  const active = groups.includes(tab) ? tab : GENERAL
  const query = words.trim().toLowerCase()
  const found = query
    ? all.filter((o) => `${o.name} ${o.about ?? ""}`.toLowerCase().includes(query))
    : all.filter((o) => groupOf(o.name) === active)
  const shownGroups = [...new Set(found.map((o) => groupOf(o.name)))]
  const tabsId = useId()
  const title = (group: string) => {
    const key = `settings.groups.${group}`
    return i18n.exists(key) ? t(key) : group
  }

  const moveTab = (event: KeyboardEvent<HTMLButtonElement>) => {
    const step = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0
    if (!step) return
    event.preventDefault()
    const next = groups[(groups.indexOf(active) + step + groups.length) % groups.length]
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
              {groups.map((group) => (
                <button
                  key={group}
                  id={`${tabsId}-${group}`}
                  type='button'
                  role='tab'
                  aria-selected={group === active}
                  aria-controls={`${tabsId}-panel`}
                  tabIndex={group === active ? 0 : -1}
                  onClick={() => setTab(group)}
                  onKeyDown={moveTab}
                  className={twMerge(
                    "-mb-px shrink-0 border-b-2 px-3 py-2 text-sm font-semibold whitespace-nowrap",
                    group === active
                      ? "border-accent text-ink"
                      : "border-transparent text-muted hover:text-ink",
                  )}
                >
                  {title(group)}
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
            {shownGroups.map((group) => (
              <section key={group} className='mb-4 last:mb-0'>
                {query && <h3 className='mb-1 font-display font-bold'>{title(group)}</h3>}
                {found
                  .filter((o) => groupOf(o.name) === group)
                  .map((option) => (
                    <OptionRow key={option.name} option={option} />
                  ))}
              </section>
            ))}
          </div>
        </Panel>
      )}
    </Page>
  )
}
