import { keepPreviousData, useQuery } from "@tanstack/react-query"
import { useClient } from "@/providers/ClientProvider"
import { COUNT_POLL, LIVE_POLL } from "./transfers.constant"
import { getTransfer, listTransfers } from "./transfers.service"
import type { FileTransfer } from "./transfers.type"

export const TRANSFERS_QUERY_KEY = {
  LIST: (peer?: string) => ["transfers", "list", peer ?? null] as const,
  ONE: (content: string, flow: string) => ["transfers", flow, content] as const,
}

/**
 * The files on their way, or only those of the peer `peer`. They change by the
 * second, so they are asked on a clock.
 */
export function useTransfers({
  live,
  peer,
  enabled = true,
}: {
  live: boolean
  peer?: string
  enabled?: boolean
}) {
  const client = useClient()
  return useQuery({
    queryKey: TRANSFERS_QUERY_KEY.LIST(peer),
    queryFn: () => listTransfers(client, peer),
    refetchInterval: live ? LIVE_POLL : COUNT_POLL,
    enabled,
    meta: { live: false },
  })
}

/** One transfer with its peers and progress; null once it ended. */
export function useTransfer(transfer: FileTransfer | undefined) {
  const client = useClient()
  const { content = "", flow = "reading" } = transfer ?? {}
  return useQuery({
    queryKey: TRANSFERS_QUERY_KEY.ONE(content, flow),
    queryFn: () => getTransfer(client, content, flow),
    refetchInterval: LIVE_POLL,
    enabled: !!transfer,
    placeholderData: keepPreviousData,
    meta: { live: false },
  })
}
