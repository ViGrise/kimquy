import type { Client } from "@/services/common/client.type"
import type { Changed } from "@/services/options/options.type"
import type {
  Folder,
  FolderInside,
  LicenseDeclaration,
  NewFile,
  NewFolder,
} from "./publishing.type"

export const listFolders = (client: Client): Promise<Folder[]> => client.call("folders", undefined)

export const addFolder = (client: Client, folder: NewFolder): Promise<Changed> =>
  client.call("addFolder", folder)

export const placeFolder = (client: Client, path: string, into: string): Promise<Changed> =>
  client.call("placeFolder", { path, into })

export const removeFolder = (client: Client, path: string): Promise<Changed> =>
  client.call("removeFolder", { path })

export const listInside = (client: Client, folder: string, path: string): Promise<FolderInside> =>
  client.call("folderInside", { folder, path })

export const declareLicense = (client: Client, declaration: LicenseDeclaration): Promise<unknown> =>
  client.call("declareLicense", declaration)

export const publishFile = (client: Client, file: NewFile): Promise<{ content: string }> =>
  client.call("publishFile", file)
