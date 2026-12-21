import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from "@tanstack/react-query"
import toast from "react-hot-toast"
import { useChangeNotice } from "@/hooks/useChangeNotice"
import { useClient } from "@/providers/ClientProvider"
import {
  createCatalog,
  followCatalog,
  listFiles,
  listListed,
  unfollowCatalog,
} from "./catalogs.service"
import type { NewCatalog } from "./catalogs.type"

export const CATALOGS_QUERY_KEY = {
  LISTED: ["catalogs", "listed"] as const,
  FILES: (catalog: string) => ["catalogs", "files", catalog] as const,
}

/** The catalogs the directories this node follows list. */
export function useListed() {
  const client = useClient()
  return useQuery({ queryKey: CATALOGS_QUERY_KEY.LISTED, queryFn: () => listListed(client) })
}

/** The files of a catalog, a page at a time. */
export function useFiles(catalog: string) {
  const client = useClient()
  return useInfiniteQuery({
    queryKey: CATALOGS_QUERY_KEY.FILES(catalog),
    queryFn: ({ pageParam }) => listFiles(client, catalog, pageParam),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (page) => page.next ?? undefined,
  })
}

export function useFollow() {
  const client = useClient()
  const queryClient = useQueryClient()
  const notice = useChangeNotice()
  return useMutation({
    mutationFn: ({ catalog, space }: { catalog: string; space: number; done: string }) =>
      followCatalog(client, catalog, space),
    onSuccess: (changed, { done }) => notice(changed, done),
    onSettled: () => queryClient.invalidateQueries(),
  })
}

export function useUnfollow() {
  const client = useClient()
  const queryClient = useQueryClient()
  const notice = useChangeNotice()
  return useMutation({
    mutationFn: ({ catalog }: { catalog: string; done: string }) =>
      unfollowCatalog(client, catalog),
    onSuccess: (changed, { done }) => notice(changed, done),
    onSettled: () => queryClient.invalidateQueries(),
  })
}

export function useCreateCatalog() {
  const client = useClient()
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: ({ catalog }: { catalog: NewCatalog; done: string }) =>
      createCatalog(client, catalog),
    onSuccess: (_created, { done }) => toast.success(done),
    onSettled: () => queryClient.invalidateQueries(),
  })
}
