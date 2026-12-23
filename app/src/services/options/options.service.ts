import type { Client } from "@/services/common/client.type"
import type { Changed, ConfigCheck, ConfigText, Option, OptionValue } from "./options.type"

export const listOptions = (client: Client, catalog?: string): Promise<Option[]> =>
  client.call("options", catalog ? { catalog } : {})

export const setOptions = (
  client: Client,
  options: Record<string, OptionValue>,
  catalog?: string,
): Promise<Changed> => client.call("setOptions", catalog ? { catalog, options } : { options })

export const checkOptions = (
  client: Client,
  options: Record<string, OptionValue>,
): Promise<ConfigCheck> => client.call("checkOptions", { options })

export const getConfigText = (client: Client): Promise<ConfigText> =>
  client.call("configText", undefined)

export const checkConfig = (client: Client, text: string): Promise<ConfigCheck> =>
  client.call("checkConfig", { text })

export const writeConfig = (client: Client, text: string): Promise<Changed> =>
  client.call("writeConfig", { text })
