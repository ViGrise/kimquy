import { twMerge } from "tailwind-merge"
import { type KeyboardEvent, useId, useState } from "react"
import { useTranslation } from "react-i18next"
import { RestartNodeButton } from "@/components/RestartNodeButton"
import { Field, Loading, Page, Panel, Problem, Segmented } from "@/components/ui"
import { useNode } from "@/services/node/node.hook"
import { useOptions } from "@/services/options/options.hook"
import { FileEditor } from "./components/FileEditor"
import { OptionRow } from "./components/OptionRow"
import { GROUPS } from "./settings.constant"

const groupOf = (name: string) => name.split(".")[0] ?? ""
const order = (group: string) => {
  const place = (GROUPS as readonly string[]).indexOf(group)
  return place === -1 ? GROUPS.length : place
}

export default function SettingsPage() {
  const { t, i18n } = useTranslation()
  const { state } = useNode()
  const options = useOptions()
  const [words, setWords] = useState("")
  const [mode, setMode] = useState<"options" | "file">("options")
  const all = options.data ?? []
  const groups = [...new Set(all.map((o) => groupOf(o.name)))].sort((a, b) => order(a) - order(b))
  const [tab, setTab] = useState<string>("network")
  const active = groups.includes(tab) ? tab : (groups[0] ?? "")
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
      <Panel>
        <dl className='grid grid-cols-[auto_minmax(0,1fr)] gap-x-5 gap-y-0.5'>
          <dt className='text-muted'>{t("settings.mode.file")}</dt>
          <dd className='break-all'>{state.config}</dd>
          <dt className='text-muted'>{t("settings.store")}</dt>
          <dd className='break-all'>{state.store}</dd>
          <dt className='text-muted'>{t("settings.version")}</dt>
          <dd>{state.version}</dd>
        </dl>
      </Panel>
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
          {!query && groups.length > 0 && (
            <div
              role='tablist'
              aria-label={t("settings.groupsLabel")}
              className='mb-3 flex overflow-x-auto border-b border-line'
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
                      ? "border-forest-600 text-ink"
                      : "border-transparent text-muted hover:text-ink",
                  )}
                >
                  {title(group)}
                </button>
              ))}
            </div>
          )}
          {options.data && found.length === 0 && (
            <p className='text-muted'>{t("settings.noMatch", { words })}</p>
          )}
          <div
            id={`${tabsId}-panel`}
            {...(query ? {} : { role: "tabpanel", "aria-labelledby": `${tabsId}-${active}` })}
          >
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
