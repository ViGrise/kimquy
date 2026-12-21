import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query"
import { useChangeNotice } from "@/hooks/useChangeNotice"
import { useClient } from "@/providers/ClientProvider"
import { NODE_SCOPE } from "./options.constant"
import { checkConfig, getConfigText, listOptions, setOptions, writeConfig } from "./options.service"
import type { Option, OptionValue } from "./options.type"

export const OPTIONS_QUERY_KEY = {
  ALL: ["options"] as const,
  SCOPE: (catalog?: string) => ["options", catalog ?? NODE_SCOPE] as const,
  CONFIG_TEXT: ["options", "configText"] as const,
  CHECK: (text: string) => ["options", "check", text] as const,
}

/** The options in effect for the node, or for a catalog. */
export function useOptions(catalog?: string) {
  const client = useClient()
  return useQuery({
    queryKey: OPTIONS_QUERY_KEY.SCOPE(catalog),
    queryFn: () => listOptions(client, catalog),
  })
}

/** An option's value, from the options loaded. */
export const optionValue = (options: Option[] | undefined, name: string) =>
  options?.find((o) => o.name === name)?.value

interface SetOptions {
  options: Record<string, OptionValue>
  /** What the change did, for the notice. */
  done: string
}

/**
 * Changes options in the node's or a catalog's scope. The new values show at
 * once and go back when the node refuses them.
 */
export function useSetOptions(catalog?: string) {
  const client = useClient()
  const queryClient = useQueryClient()
  const notice = useChangeNotice()
  const key = OPTIONS_QUERY_KEY.SCOPE(catalog)
  return useMutation({
    mutationFn: ({ options }: SetOptions) => setOptions(client, options, catalog),
    onMutate: async ({ options }) => {
      await queryClient.cancelQueries({ queryKey: key })
      const before = queryClient.getQueryData<Option[]>(key)
      queryClient.setQueryData<Option[]>(key, (shown) =>
        shown?.map((option) =>
          option.name in options
            ? {
                ...option,
                value: options[option.name] ?? option.default,
                origin: options[option.name] === null ? "default" : catalog ? "catalog" : "node",
              }
            : option,
        ),
      )
      return { before }
    },
    onError: (_error, _change, context) => queryClient.setQueryData(key, context?.before),
    onSuccess: (changed, { done }) => notice(changed, done),
    onSettled: () => queryClient.invalidateQueries(),
  })
}

/** The configuration file as text. */
export function useConfigText() {
  const client = useClient()
  return useQuery({
    queryKey: OPTIONS_QUERY_KEY.CONFIG_TEXT,
    queryFn: () => getConfigText(client),
  })
}

/** Whether the node would accept `text` as its configuration file; asked once text is given. */
export function useConfigCheck(text: string | undefined) {
  const client = useClient()
  return useQuery({
    queryKey: OPTIONS_QUERY_KEY.CHECK(text ?? ""),
    queryFn: () => checkConfig(client, text ?? ""),
    enabled: text !== undefined,
    meta: { live: false },
  })
}

export function useWriteConfig() {
  const client = useClient()
  const queryClient = useQueryClient()
  const notice = useChangeNotice()
  return useMutation({
    mutationFn: ({ text }: { text: string; done: string }) => writeConfig(client, text),
    onSuccess: (changed, { done }) => notice(changed, done),
    onSettled: () => queryClient.invalidateQueries(),
  })
}
