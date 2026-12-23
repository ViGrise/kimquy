import { useTranslation } from "react-i18next"
import { Country } from "@/components/Country"
import { Pill } from "@/components/ui"
import type { Route } from "@/services/node/node.type"

/** The address to sort a peer by: its IP address, or the name of its relay. */
export function addressText(route: Route | null): string | null {
  if (!route) return null
  if (route.address !== null) return route.address
  try {
    return new URL(route.relay).hostname
  } catch {
    return route.relay
  }
}

/** Where a peer is reached: its IP address with its country, or the relay between, which hides both. */
export function PeerAddress({
  route,
  country,
  declaredCountry,
}: {
  route: Route | null
  country: string | null
  declaredCountry?: string | null
}) {
  const { t } = useTranslation()
  const relayed = route?.address === null
  const shown = relayed ? declaredCountry : country
  return (
    <span className='flex flex-wrap items-center gap-x-2 tabular-nums'>
      {addressText(route) ?? (
        <span className='font-normal text-muted'>{t("common.peer.away")}</span>
      )}
      {relayed && <Pill tone='neutral'>{t("common.peer.relay")}</Pill>}
      {shown && (
        <span className='inline-flex items-center gap-1 font-normal text-muted'>
          <Country code={shown} />
          {relayed && <span>{t("common.peer.declared")}</span>}
        </span>
      )}
    </span>
  )
}
