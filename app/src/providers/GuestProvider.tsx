import { QueryClient, QueryClientProvider } from "@tanstack/react-query"
import { type ReactNode, createContext, useContext, useEffect, useState } from "react"
import { Toaster } from "react-hot-toast"
import type { GuestClient } from "@/services/guest/guest.type"
import { I18nProvider } from "./I18nProvider"

const GuestContext = createContext<GuestClient | null>(null)

export function useGuestClient(): GuestClient {
  const client = useContext(GuestContext)
  if (!client) throw new Error("no client")
  return client
}

/** Asks again what the page shows each time guests may see something else. */
function Changes({ client, queryClient }: { client: GuestClient; queryClient: QueryClient }) {
  useEffect(
    () => client.watch(() => void queryClient.invalidateQueries({ queryKey: ["guest"] })),
    [client, queryClient],
  )
  return null
}

/** What the pages for guests need around them. */
export function GuestProvider({ client, children }: { client: GuestClient; children: ReactNode }) {
  const [queryClient] = useState(
    () =>
      new QueryClient({
        defaultOptions: { queries: { staleTime: 30_000, retry: 1, refetchOnWindowFocus: false } },
      }),
  )
  return (
    <GuestContext value={client}>
      <QueryClientProvider client={queryClient}>
        <Changes client={client} queryClient={queryClient} />
        <I18nProvider>
          <Toaster toastOptions={{ className: "!rounded-none !bg-forest-900 !text-mint-100" }} />
          {children}
        </I18nProvider>
      </QueryClientProvider>
    </GuestContext>
  )
}
