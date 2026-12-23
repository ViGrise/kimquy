import { useState } from "react"
import { useTranslation } from "react-i18next"
import type { Option } from "@/services/options/options.type"
import { groupOf, isChanged } from "@/utils/options"
import { ADVANCED } from "../settings.constant"
import { OptionRow } from "./OptionRow"

/** The name of a group of options, or its name in the configuration file. */
export function useGroupTitle() {
  const { t, i18n } = useTranslation()
  return (group: string) => {
    const key = `settings.groups.${group}`
    return i18n.exists(key) ? t(key) : group
  }
}

/** The options of a tab by group, with those that few people change folded away below. */
export function OptionTab({ groups, options }: { groups: string[]; options: Option[] }) {
  const { t } = useTranslation()
  const advanced = options.filter((option) => ADVANCED.includes(option.name))
  const usual = options.filter((option) => !ADVANCED.includes(option.name))
  // What the operator set stays in sight.
  const [open, setOpen] = useState(() => advanced.some(isChanged))
  return (
    <>
      <OptionGroups groups={groups} options={usual} titled={groups.length > 1} />
      {advanced.length > 0 && (
        <details
          open={open}
          onToggle={(event) => setOpen(event.currentTarget.open)}
          className='mt-2 border-t border-line pt-3'
        >
          <summary className='min-h-control cursor-pointer font-display font-bold'>
            {t("settings.advanced", { number: advanced.length })}
          </summary>
          <OptionGroups groups={groups} options={advanced} />
        </details>
      )}
    </>
  )
}

/** Options under the names of their groups. */
export function OptionGroups({
  groups,
  options,
  titled = false,
}: {
  groups: string[]
  options: Option[]
  titled?: boolean
}) {
  const title = useGroupTitle()
  return groups.map((group) => {
    const own = options.filter((option) => groupOf(option.name) === group)
    if (own.length === 0) return null
    return (
      <section key={group} id={titled ? `settings-${group}` : undefined} className='mb-5 last:mb-0'>
        {titled && <h2 className='font-display text-lg font-bold'>{title(group)}</h2>}
        {own.map((option) => (
          <OptionRow key={option.name} option={option} />
        ))}
      </section>
    )
  })
}
