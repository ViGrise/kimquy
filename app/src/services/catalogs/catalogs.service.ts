import type { Client } from "@/services/common/client.type"
import type { Changed } from "@/services/options/options.type"
import type {
  Details,
  Entry,
  FilesPage,
  FolderPage,
  ListedCatalog,
  NewCatalog,
  OwnerRequest,
  OwnerRequestFiles,
  WaitingFiles,
} from "./catalogs.type"

export const listListed = (client: Client): Promise<ListedCatalog[]> =>
  client.call("listed", undefined)

export const listFiles = (client: Client, catalog: string, after?: string): Promise<FilesPage> =>
  client.call("files", after ? { catalog, after } : { catalog })

export const listFolder = (
  client: Client,
  catalog: string,
  path: string,
  skip: number,
): Promise<FolderPage> => client.call("catalogFolder", { catalog, path, skip })

export const followCatalog = (client: Client, catalog: string, space: number): Promise<Changed> =>
  client.call("follow", { catalog, space })

export const unfollowCatalog = (client: Client, catalog: string): Promise<Changed> =>
  client.call("unfollow", { catalog })

export const createCatalog = (
  client: Client,
  catalog: NewCatalog,
): Promise<{ id: string; recoveryKey: string | null }> => client.call("createCatalog", catalog)

export const readDetails = (client: Client, catalog: string): Promise<Details> =>
  client.call("details", { catalog })

export const listEntries = (
  client: Client,
  catalog: string,
): Promise<{ total: number; entries: Entry[] }> => client.call("entries", { catalog })

export const reviewCatalog = (client: Client, catalog: string): Promise<WaitingFiles> =>
  client.call("review", { catalog })

/** Approves the files that waited at `version`, or only `files` of them. */
export const approveFiles = (
  client: Client,
  catalog: string,
  version: string,
  files?: string[],
): Promise<{ approved: number }> =>
  client.call("approve", files ? { catalog, version, files } : { catalog, version })

/** Writes a request for the owner of a catalog; answers with the key that asks. */
export const requestOwner = (
  client: Client,
  catalog: string,
  files: OwnerRequestFiles,
): Promise<OwnerRequest> => client.call("requestOwner", { catalog, ...files })

export const signerKey = (client: Client, catalog: string): Promise<{ key: string }> =>
  client.call("signerKey", { catalog })
