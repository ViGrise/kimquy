import type { Client } from "@/services/common/client.type"
import type { Changed } from "@/services/options/options.type"
import type { FilesPage, ListedCatalog, NewCatalog } from "./catalogs.type"

export const listListed = (client: Client): Promise<ListedCatalog[]> =>
  client.call("listed", undefined)

export const listFiles = (client: Client, catalog: string, after?: string): Promise<FilesPage> =>
  client.call("files", after ? { catalog, after } : { catalog })

export const followCatalog = (client: Client, catalog: string, space: number): Promise<Changed> =>
  client.call("follow", { catalog, space })

export const unfollowCatalog = (client: Client, catalog: string): Promise<Changed> =>
  client.call("unfollow", { catalog })

export const createCatalog = (client: Client, catalog: NewCatalog): Promise<{ id: string }> =>
  client.call("createCatalog", catalog)
