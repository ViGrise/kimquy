import type { Client } from "@/services/common/client.type"
import type { Keys } from "./keys.type"

export const listKeys = (client: Client): Promise<Keys> => client.call("keys", undefined)

/** Fails unless the file `recovery` is the recovery key of the catalog. */
export const checkRecoveryKey = (
  client: Client,
  catalog: string,
  recovery: string,
): Promise<{ checked: true }> => client.call("checkRecoveryKey", { catalog, recovery })
