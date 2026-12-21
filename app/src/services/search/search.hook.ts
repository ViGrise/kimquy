import { keepPreviousData, useQuery } from "@tanstack/react-query"
import { useClient } from "@/providers/ClientProvider"
import { search } from "./search.service"

export const SEARCH_QUERY_KEY = {
  TEXT: (text: string) => ["search", text] as const,
}

/** The files the index finds for `text`; nothing is asked for no text. */
export function useSearch(text: string) {
  const client = useClient()
  return useQuery({
    queryKey: SEARCH_QUERY_KEY.TEXT(text),
    queryFn: () => search(client, { text }),
    enabled: text !== "",
    placeholderData: keepPreviousData,
    meta: { live: false },
  })
}
