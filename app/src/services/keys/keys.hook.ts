import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query"
import { useClient } from "@/providers/ClientProvider"
import type { GivenFile } from "@/services/catalogs/catalogs.type"
import { checkRecoveryKey, listKeys } from "./keys.service"

export const KEYS_QUERY_KEY = { ALL: ["keys"] as const }

/** The keys this node holds. */
export function useKeys() {
  const client = useClient()
  return useQuery({ queryKey: KEYS_QUERY_KEY.ALL, queryFn: () => listKeys(client) })
}

/** Shows the node a copy of the recovery key of `catalog`. */
export function useCheckRecoveryKey(catalog: string) {
  const client = useClient()
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: (recovery: GivenFile) => checkRecoveryKey(client, catalog, recovery),
    onSettled: () => queryClient.invalidateQueries({ queryKey: KEYS_QUERY_KEY.ALL }),
  })
}
