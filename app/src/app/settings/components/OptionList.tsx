import { useTranslation } from "react-i18next"
import type { Option } from "@/services/options/options.type"
import { groupOf, isChanged } from "@/utils/options"
import { ADVANCED } from "../settings.constant"
import { OptionRow } from "./OptionRow"
import { Section } from "./Section"

const rows = (options: Option[]) =>
  options.map((option) => <OptionRow key={option.name} option={option} />)

/** Options in a section for each of `groups`. */
export function OptionGroups({
  groups,
  options,
  fixed,
}: {
  groups: string[]
  options: Option[]
  /** Whether the sections stay open. */
  fixed?: boolean
}) {
  const { t, i18n } = useTranslation()
  return groups.map((group) => {
    const own = options.filter((option) => groupOf(option.name) === group)
    if (own.length === 0) return null
    const key = `settings.groups.${group}`
    // A node may have groups that this page has no name for.
    const title = i18n.exists(key) ? t(key) : group
    return (
      <Section key={group} name={group} title={title} options={own} fixed={fixed}>
        {rows(own)}
      </Section>
    )
  })
}

/** The options of a tab by group, with those that few people change in a section of their own. */
export function OptionTab({
  name,
  groups,
  options,
}: {
  name: string
  groups: string[]
  options: Option[]
}) {
  const { t } = useTranslation()
  const own = options.filter((option) => groups.includes(groupOf(option.name)))
  const advanced = own.filter((option) => ADVANCED.includes(option.name))
  const usual = own.filter((option) => !ADVANCED.includes(option.name))
  return (
    <>
      <OptionGroups groups={groups} options={usual} />
      {advanced.length > 0 && (
        <Section
          name={`${name}-advanced`}
          title={t("settings.advanced")}
          options={advanced}
          // What the operator set stays in sight.
          opened={advanced.some(isChanged)}
        >
          {rows(advanced)}
        </Section>
      )}
    </>
  )
}
