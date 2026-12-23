import { keepPreviousData, useQuery } from "@tanstack/react-query"
import { useClient } from "@/providers/ClientProvider"

export const PATHS_QUERY_KEY = {
  FOLDER: (path: string) => ["paths", path] as const,
}

/** What the folder at `path` on the node's machine holds, or the closest one above it. */
export function useBrowse(path: string) {
  const client = useClient()
  return useQuery({
    queryKey: PATHS_QUERY_KEY.FOLDER(path),
    queryFn: () => client.call("browse", path ? { path } : {}),
    placeholderData: keepPreviousData,
    retry: false,
    meta: { live: false },
  })
}
