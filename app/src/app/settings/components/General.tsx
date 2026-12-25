import { useMutation, useQuery } from "@tanstack/react-query"
import type { ReactNode } from "react"
import toast from "react-hot-toast"
import { useTranslation } from "react-i18next"
import { Button, Segmented, Select, Toggle } from "@/components/ui"
import { useCopy } from "@/hooks/useCopy"
import { LANGUAGE_NAMES, LOCALE } from "@/i18n/constant"
import { useClient } from "@/providers/ClientProvider"
import type { SystemWay } from "@/services/common/client.type"
import { useNode } from "@/services/node/node.hook"
import { type Theme, useAppearanceStore } from "@/stores/useAppearanceStore"
import { Card } from "./Card"
import { OwnName } from "./OwnName"

/** Cards that share the rows of their grid, so their titles are as high. */
const SIDE_BY_SIDE = "lg:row-span-2 lg:grid lg:grid-rows-subgrid lg:gap-y-0"

const THEMES: Theme[] = ["system", "light", "dark"]

/** The name of the node and where it keeps its files, and how the app looks. */
export function General() {
  const { t } = useTranslation()
  const { overview, state } = useNode()
  const { theme, language, change } = useAppearanceStore()
  const copy = useCopy()
  const { system } = useClient()
  return (
    <div className='grid gap-3 lg:grid-cols-2'>
      <Card
        className={SIDE_BY_SIDE}
        title={t("settings.node.title")}
        note={t("settings.node.note")}
      >
        <OwnName />
        <dl className='grid grid-cols-[max-content_minmax(0,1fr)] gap-x-5 gap-y-1.5'>
          <Fact name={t("network.nodeId")}>
            <span className='flex items-start gap-2'>
              <code className='min-w-0 flex-1 text-sm break-all'>{overview.publicKey}</code>
              <Button
                className='shrink-0'
                onClick={() => copy(overview.publicKey, t("settings.node.copied"))}
              >
                {t("settings.node.copy")}
              </Button>
            </span>
          </Fact>
          <Fact name={t("settings.version")}>{state.version}</Fact>
          <Fact name={t("settings.mode.file")}>
            <bdi>{state.config}</bdi>
          </Fact>
          <Fact name={t("settings.store")}>
            <bdi>{state.store}</bdi>
          </Fact>
        </dl>
      </Card>
      <Card className={SIDE_BY_SIDE} title={t("settings.app.title")} note={t("settings.app.note")}>
        <div className='flex flex-col items-start gap-1'>
          <span className='text-sm font-semibold'>{t("settings.app.theme")}</span>
          <Segmented
            label={t("settings.app.theme")}
            value={theme}
            options={THEMES.map((one): [Theme, string] => [one, t(`settings.app.themes.${one}`)])}
            change={(one) => change({ theme: one })}
          />
        </div>
        <div className='flex max-w-xs flex-col gap-1'>
          <Select
            label={t("settings.app.language")}
            icon='globe'
            value={language}
            options={[
              ["system", t("settings.app.languageSystem")],
              ...Object.values(LOCALE).map((one): [string, string] => [one, LANGUAGE_NAMES[one]]),
            ]}
            change={(one) => change({ language: one as typeof language })}
          />
          <p className='text-sm text-muted'>{t("settings.app.languageNote")}</p>
        </div>
        {system && <StartsAlong system={system} />}
      </Card>
    </div>
  )
}

/** Whether the app starts with the computer, which the system keeps. */
function StartsAlong({ system }: { system: SystemWay }) {
  const { t } = useTranslation()
  const starts = useQuery({
    queryKey: ["system", "startsAlong"],
    queryFn: () => system.startsAlong(),
    meta: { live: false },
  })
  const change = useMutation({
    mutationFn: (on: boolean) => system.startAlong(on),
    onError: (e) => toast.error(e.message),
    onSettled: () => starts.refetch(),
  })
  return (
    <div className='border-t border-line-soft'>
      <Toggle
        label={t("settings.app.startsAlong")}
        note={t("settings.app.startsAlongNote")}
        on={change.isPending ? change.variables : (starts.data ?? false)}
        busy={change.isPending}
        disabled={starts.data === undefined}
        change={(on) => change.mutate(on)}
      />
    </div>
  )
}

const Fact = ({ name, children }: { name: string; children: ReactNode }) => (
  <>
    <dt className='text-muted'>{name}</dt>
    <dd className='break-all'>{children}</dd>
  </>
)
