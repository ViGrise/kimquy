import { Providers } from "@/providers"
import type { Client } from "@/services/common/client.type"
import Router from "./router"

export const App = ({ client }: { client: Client }) => (
  <Providers client={client}>
    <Router />
  </Providers>
)
