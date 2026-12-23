import { useState } from "react"
import { useTranslation } from "react-i18next"
import { Button, Field, Loading, Panel, PanelTitle, Problem, Toggle } from "@/components/ui"
import { optionValue, useOptions, useSetOptions } from "@/services/options/options.hook"
import type { OptionValue } from "@/services/options/options.type"
import { isChanging, listOf } from "@/utils/options"

/** The relays of the node, and whether everything goes through them. */
export function Relays() {
  const { t } = useTranslation()
  const options = useOptions()
  const set = useSetOptions()
  const [relay, setRelay] = useState("")
  const relays = listOf(optionValue(options.data, "network.relays"))
  const hidden = optionValue(options.data, "network.address") === "relay-only"
  return (
    <Panel>
      <PanelTitle note={t("network.relays.note")}>{t("network.relays.title")}</PanelTitle>
      {options.isPending ? (
        <Loading text={t("common.loadingSettings")} />
      ) : (
        <>
          <ul className='mb-2 flex flex-col'>
            {relays.map((url) => (
              <li
                key={url}
                className='flex items-center justify-between gap-3 border-b border-line-soft py-1'
              >
                <span className='min-w-0 break-all'>{url}</span>
                <Button
                  onClick={() =>
                    set.mutate({
                      options: { "network.relays": relays.filter((other) => other !== url) },
                      done: t("network.relays.removed"),
                    })
                  }
                >
                  {t("network.relays.remove")}
                </Button>
              </li>
            ))}
          </ul>
          <div className='flex flex-wrap items-end gap-2'>
            <Field
              label={t("network.relays.address")}
              placeholder={t("network.relays.addressPlaceholder")}
              value={relay}
              onChange={(e) => setRelay(e.target.value)}
            />
            <Button
              disabled={!/^https?:\/\/./.test(relay.trim())}
              loading={isChanging(set, "network.relays")}
              onClick={() =>
                set.mutate(
                  {
                    options: { "network.relays": [...new Set([...relays, relay.trim()])] },
                    done: t("network.relays.added"),
                  },
                  { onSuccess: () => setRelay("") },
                )
              }
            >
              {t("network.relays.add")}
            </Button>
          </div>
          <div className='mt-2'>
            <Toggle
              label={t("network.hide.label")}
              note={t("network.hide.note")}
              on={hidden}
              busy={isChanging(set, "network.address")}
              change={(on) => {
                // A port to listen on is refused together with a hidden address.
                const next: Record<string, OptionValue> = on
                  ? { "network.address": "relay-only", "network.bind": null }
                  : { "network.address": "public" }
                set.mutate({
                  options: next,
                  done: on ? t("network.hide.on") : t("network.hide.off"),
                })
              }}
            />
          </div>
        </>
      )}
      {set.error && <Problem>{set.error.message}</Problem>}
    </Panel>
  )
}
