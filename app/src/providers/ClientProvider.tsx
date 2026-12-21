import { type ReactNode, createContext, useContext } from "react"
import type { Client } from "@/services/common/client.type"

const ClientContext = createContext<Client | null>(null)

export function ClientProvider({ client, children }: { client: Client; children: ReactNode }) {
  return <ClientContext value={client}>{children}</ClientContext>
}

export function useClient(): Client {
  const client = useContext(ClientContext)
  if (!client) throw new Error("no client")
  return client
}
