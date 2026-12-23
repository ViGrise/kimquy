import { useQuery } from "@tanstack/react-query"
import { useClient } from "@/providers/ClientProvider"
import { getTerminal } from "./terminal.service"

export const TERMINAL_QUERY_KEY = ["terminal"] as const

/** Whether the node offers a terminal. A node of an earlier version has none to tell of. */
export function useTerminal(running = true) {
  const client = useClient()
  return useQuery({
    queryKey: TERMINAL_QUERY_KEY,
    queryFn: () => getTerminal(client),
    enabled: running && client.terminal !== null,
    retry: false,
  })
}
