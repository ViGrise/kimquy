import type { Client } from "@/services/common/client.type"
import type { Hit, SearchQuery } from "./search.type"

export const search = (client: Client, query: SearchQuery): Promise<Hit[]> =>
  client.call("search", query)
