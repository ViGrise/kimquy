import { useInfiniteQuery, useQuery } from "@tanstack/react-query"
import { useGuestClient } from "@/providers/GuestProvider"

const GUEST_QUERY_KEY = {
  CATALOGS: ["guest", "catalogs"] as const,
  NODE: ["guest", "node"] as const,
  HEALTH: (catalog: string) => ["guest", "health", catalog] as const,
  FOLDER: (catalog: string, path: string) => ["guest", "folder", catalog, path] as const,
  SEARCH: (text: string) => ["guest", "search", text] as const,
}

/** How soon the health of a catalog is asked again while the node finds it out, in milliseconds. */
const HEALTH_AGAIN = 5_000

export function useGuestCatalogs() {
  const client = useGuestClient()
  return useQuery({
    queryKey: GUEST_QUERY_KEY.CATALOGS,
    queryFn: () => client.call("catalogs", undefined),
  })
}

export function useGuestNode() {
  const client = useGuestClient()
  return useQuery({
    queryKey: GUEST_QUERY_KEY.NODE,
    queryFn: () => client.call("node", undefined),
  })
}

/** How safe the files of a catalog are; null while the node finds it out. */
export function useGuestHealth(catalog: string) {
  const client = useGuestClient()
  return useQuery({
    queryKey: GUEST_QUERY_KEY.HEALTH(catalog),
    queryFn: () => client.call("health", { catalog }),
    refetchInterval: (query) => (query.state.data === null ? HEALTH_AGAIN : false),
  })
}

/** What a folder of a catalog holds, a page at a time. */
export function useGuestFolder(catalog: string, path: string) {
  const client = useGuestClient()
  return useInfiniteQuery({
    queryKey: GUEST_QUERY_KEY.FOLDER(catalog, path),
    queryFn: ({ pageParam }) => client.call("catalogFolder", { catalog, path, skip: pageParam }),
    initialPageParam: 0,
    getNextPageParam: (page) => page.next ?? undefined,
  })
}

export function useGuestSearch(text: string) {
  const client = useGuestClient()
  return useQuery({
    queryKey: GUEST_QUERY_KEY.SEARCH(text),
    queryFn: () => client.call("search", { text }),
    enabled: text !== "",
  })
}
