import { Trans, useTranslation } from "react-i18next"
import { Button, Panel, PanelTitle } from "@/components/ui"
import { useCopy } from "@/hooks/useCopy"
import { SETTING, TABLE } from "../terminal.constant"

/** Tells how the terminal is turned on, which nobody can do from here. */
export function TurnedOff({ config }: { config: string }) {
  const { t } = useTranslation()
  const copy = useCopy()
  return (
    <Panel>
      <PanelTitle>{t("terminal.off.title")}</PanelTitle>
      <div className='flex max-w-2xl flex-col items-start gap-2'>
        <p>{t("terminal.off.text")}</p>
        <p>
          <Trans i18nKey='terminal.off.how' components={{ code: <code /> }} />
        </p>
        <code className='text-sm break-all'>{config}</code>
        <pre className='w-full overflow-x-auto border border-line bg-paper px-3 py-2 text-sm'>
          {`${TABLE}\n${SETTING}`}
        </pre>
        <Button onClick={() => copy(SETTING, t("terminal.copied"))}>
          {t("terminal.off.copy")}
        </Button>
      </div>
    </Panel>
  )
}
