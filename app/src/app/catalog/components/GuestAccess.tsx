import { useTranslation } from "react-i18next"
import { Link } from "react-router"
import { Loading, Panel, PanelTitle, Problem, Select, Toggle } from "@/components/ui"
import { settingsPath } from "@/config/router"
import type { Catalog } from "@/services/node/node.type"
import { optionValue, useOptions, useSetOptions } from "@/services/options/options.hook"
import { isChanging } from "@/utils/options"

const DOWNLOADS = ["none", "whole", "all"] as const

/** Whether guests see a catalog, and which of its files they may download. */
export function GuestAccess({ catalog }: { catalog: Catalog }) {
  const { t } = useTranslation()
  const node = useOptions()
  const options = useOptions(catalog.id)
  const set = useSetOptions(catalog.id)
  const error = options.error ?? node.error
  if (!options.data || !node.data) {
    return (
      <Panel className='min-h-28'>
        <PanelTitle>{t("settings.groups.guest")}</PanelTitle>
        {error ? (
          <Problem>{error.message}</Problem>
        ) : (
          <Loading text={t("common.loadingSettings")} />
        )}
      </Panel>
    )
  }
  const shown = optionValue(options.data, "guest.show") === true
  const page = optionValue(node.data, "guest.listen")
  return (
    <Panel>
      <PanelTitle>{t("settings.groups.guest")}</PanelTitle>
      <Toggle
        label={t("catalog.guest.show")}
        note={t("catalog.guest.showNote")}
        on={shown}
        busy={isChanging(set, "guest.show")}
        change={(on) =>
          set.mutate({
            options: { "guest.show": on },
            done: on ? t("catalog.guest.on") : t("catalog.guest.off"),
          })
        }
      />
      {shown && (
        <div className='mt-3 max-w-sm'>
          <Select
            label={t("catalog.guest.downloads")}
            value={String(optionValue(options.data, "guest.downloads"))}
            options={DOWNLOADS.map((one): [string, string] => [one, t(`catalog.guest.${one}`)])}
            change={(one) =>
              set.mutate({
                options: { "guest.downloads": one },
                done: t("settings.changed", { name: t("catalog.guest.downloads") }),
              })
            }
          />
          <p className='mt-1 text-sm text-muted'>{t("catalog.guest.allNote")}</p>
        </div>
      )}
      {shown && !page && (
        <p className='mt-3 text-sm text-warn-ink'>
          {t("catalog.guest.noPage")}{" "}
          <Link to={settingsPath("guest")} className='font-semibold underline'>
            {t("settings.title")}
          </Link>
        </p>
      )}
      {set.error && <Problem>{set.error.message}</Problem>}
    </Panel>
  )
}
