import { useState } from "react"
import { useTranslation } from "react-i18next"
import { JoinForm } from "@/components/JoinForm"
import { Button, Field, Loading, Page, Panel, PanelTitle, Problem, Toggle } from "@/components/ui"
import { useCopy } from "@/hooks/useCopy"
import { useNode } from "@/services/node/node.hook"
import { optionValue, useOptions, useSetOptions } from "@/services/options/options.hook"
import type { OptionValue } from "@/services/options/options.type"
import { isChanging, listOf } from "@/utils/options"
import { NetworkMap } from "./components/NetworkMap"

export default function NetworkPage() {
  const { t } = useTranslation()
  const { overview } = useNode()
  const copy = useCopy()
  const options = useOptions()
  const seeds = listOf(optionValue(options.data, "network.seeds"))
  return (
    <Page
      title={t("network.title")}
      note={
        overview.contacts > 0
          ? t("network.contacts", { count: overview.contacts })
          : t("network.noContacts")
      }
    >
      <div className='flex flex-wrap items-start gap-2.5'>
        <Panel className='flex-[1_1_380px]'>
          <PanelTitle note={t("network.invite.note")}>{t("network.invite.title")}</PanelTitle>
          {overview.invite ? (
            <div className='flex flex-col gap-2'>
              <code className='max-h-28 overflow-y-auto bg-paper p-2.5 text-sm break-all'>
                {overview.invite}
              </code>
              <div>
                <Button
                  look='main'
                  onClick={() => copy(overview.invite ?? "", t("layout.invite.copied"))}
                >
                  {t("layout.invite.copy")}
                </Button>
              </div>
            </div>
          ) : (
            <p className='text-muted'>{t("network.invite.none")}</p>
          )}
          <div className='mt-3 border-t border-line-soft pt-2.5'>
            <h3 className='text-sm font-semibold'>{t("network.nodeId")}</h3>
            <code className='block text-sm break-all text-muted'>{overview.publicKey}</code>
          </div>
        </Panel>
        <Panel className='flex-[1_1_380px]'>
          <PanelTitle
            note={
              seeds.length > 0
                ? t("network.join.inUse", { count: seeds.length })
                : t("overview.first.joinNote")
            }
          >
            {t("network.join.title")}
          </PanelTitle>
          <JoinForm />
        </Panel>
      </div>
      <NetworkMap />
      <Relays />
    </Page>
  )
}

function Relays() {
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
