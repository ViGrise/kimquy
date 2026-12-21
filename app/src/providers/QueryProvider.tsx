import { QueryClient, QueryClientProvider } from "@tanstack/react-query"
import { type ReactNode, useEffect, useState } from "react"
import { SignedOut } from "@/services/common/client"
import { useClient } from "./ClientProvider"

/** Asks again what the node shows each time it did something. */
function NodeEvents({ queryClient }: { queryClient: QueryClient }) {
  const client = useClient()
  useEffect(
    () =>
      client.watch(() => {
        // A query marked `live: false` costs the network or depends on what
        // the person typed, so an event of the node leaves it be.
        void queryClient.invalidateQueries({ predicate: (query) => query.meta?.live !== false })
      }),
    [client, queryClient],
  )
  return null
}

export function QueryProvider({ children }: { children: ReactNode }) {
  const [queryClient] = useState(
    () =>
      new QueryClient({
        defaultOptions: {
          queries: {
            staleTime: 5_000,
            // A page without a session stays without one until the person opens the address with the token.
            retry: (failures, error) => !(error instanceof SignedOut) && failures < 1,
            refetchOnWindowFocus: false,
          },
          mutations: { retry: false },
        },
      }),
  )
  return (
    <QueryClientProvider client={queryClient}>
      <NodeEvents queryClient={queryClient} />
      {children}
    </QueryClientProvider>
  )
}
