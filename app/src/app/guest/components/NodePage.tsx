import { Trans, useTranslation } from "react-i18next"
import { Country } from "@/components/Country"
import { Button, Loading, Page, Panel, PanelTitle, Problem } from "@/components/ui"
import { useCopy } from "@/hooks/useCopy"
import { useGuestClient } from "@/providers/GuestProvider"
import { useGuestNode } from "@/services/guest/guest.hook"
import type { GuestNode } from "@/services/guest/guest.type"
import { number, size } from "@/utils/format"
import { CountryMap } from "./CountryMap"
import { Fact } from "./Fact"

/** What the operator shows of the node itself. */
export function NodePage() {
  const { t } = useTranslation()
  const { name } = useGuestClient()
  const node = useGuestNode()
  const { about, map, invite } = node.data ?? {}
  return (
    <Page title={name ?? t("settings.node.title")} note={name && t("settings.node.title")}>
      {node.error && <Problem>{node.error.message}</Problem>}
      {node.isPending && <Loading text={t("layout.state.looking")} />}
      {(about || invite) && (
        <div className='flex flex-wrap gap-2.5'>
          {about && <About about={about} />}
          {invite && <Invite invite={invite} />}
        </div>
      )}
      {map && <Contacts map={map} />}
    </Page>
  )
}

function About({ about }: { about: NonNullable<GuestNode["about"]> }) {
  const { t } = useTranslation()
  return (
    <Panel className='flex-[1_1_320px]'>
      <PanelTitle>{t("settings.node.title")}</PanelTitle>
      <dl className='grid grid-cols-[max-content_1fr] gap-x-6 gap-y-1'>
        <Fact name={t("overview.metric.held")}>{size(about.used)}</Fact>
        <Fact name={t("network.map.contacts.label")}>{number(about.contacts)}</Fact>
        <Fact name={t("settings.version")}>{about.version}</Fact>
        <Fact name={t("network.nodeId")}>
          <code className='text-sm break-all'>{about.publicKey}</code>
        </Fact>
      </dl>
    </Panel>
  )
}

function Invite({ invite }: { invite: string }) {
  const { t } = useTranslation()
  const copy = useCopy()
  return (
    <Panel className='flex-[1_1_320px]'>
      <PanelTitle note={t("guest.inviteNote")}>{t("guest.invite")}</PanelTitle>
      <code className='mb-2 block max-h-28 overflow-y-auto bg-paper p-2.5 text-sm break-all'>
        {invite}
      </code>
      <Button onClick={() => copy(invite, t("layout.invite.copied"))}>
        {t("layout.invite.copy")}
      </Button>
    </Panel>
  )
}

function Contacts({ map }: { map: NonNullable<GuestNode["map"]> }) {
  const { t } = useTranslation()
  const ranked = Object.entries(map.countries).sort(
    ([a, one], [b, other]) => other - one || a.localeCompare(b),
  )
  const placed = ranked.reduce((sum, [, count]) => sum + count, 0)
  return (
    <Panel>
      <PanelTitle note={t("network.map.contacts.note")}>{t("network.map.title")}</PanelTitle>
      <div className='flex flex-wrap items-start gap-4'>
        <div className='min-w-0 flex-[3_1_420px] max-md:basis-full'>
          <CountryMap home={map.country} countries={map.countries} />
        </div>
        <div className='flex-[1_1_220px] text-sm'>
          <p className='mb-1 text-muted'>
            {placed + map.unplaced === 0
              ? t("network.noContacts")
              : t("network.map.contacts.placed", { count: placed })}
          </p>
          <ol className='flex max-h-96 flex-col overflow-y-auto'>
            {ranked.map(([country, count]) => (
              <li
                key={country}
                className='flex items-center justify-between gap-3 border-b border-line-soft py-1 tabular-nums'
              >
                <Country code={country} />
                {number(count)}
              </li>
            ))}
          </ol>
          {map.unplaced > 0 && (
            <p className='mt-2 text-muted'>{t("network.map.unplaced", { count: map.unplaced })}</p>
          )}
        </div>
      </div>
      <p className='mt-2 text-xs text-muted'>
        {t("network.map.about")}{" "}
        <Trans
          i18nKey='network.map.credit'
          components={{
            source: (
              <a href='https://db-ip.com' target='_blank' rel='noreferrer' className='underline' />
            ),
          }}
        />
      </p>
    </Panel>
  )
}
