import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from "@tanstack/react-query"
import toast from "react-hot-toast"
import { useChangeNotice } from "@/hooks/useChangeNotice"
import { useClient } from "@/providers/ClientProvider"
import type { Signed } from "@/services/common/client.type"
import {
  approveFiles,
  createCatalog,
  followCatalog,
  listEntries,
  listFiles,
  listFolder,
  listListed,
  readDetails,
  requestOwner,
  reviewCatalog,
  signerKey,
  unfollowCatalog,
} from "./catalogs.service"
import type { NewCatalog, OwnerRequestFiles, SignedChanges } from "./catalogs.type"

export const CATALOGS_QUERY_KEY = {
  LISTED: ["catalogs", "listed"] as const,
  FILES: (catalog: string) => ["catalogs", "files", catalog] as const,
  FOLDER: (catalog: string, path: string) => ["catalogs", "folder", catalog, path] as const,
  DETAILS: (catalog: string) => ["catalogs", "details", catalog] as const,
  ENTRIES: (catalog: string) => ["catalogs", "entries", catalog] as const,
  REVIEW: (catalog: string, count: number) => ["catalogs", "review", catalog, count] as const,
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

/** What the folder `path` of a catalog holds, a page at a time. */
export function useFolder(catalog: string, path: string) {
  const client = useClient()
  return useInfiniteQuery({
    queryKey: CATALOGS_QUERY_KEY.FOLDER(catalog, path),
    queryFn: ({ pageParam }) => listFolder(client, catalog, path, pageParam),
    initialPageParam: 0,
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

/** What a catalog says about itself, and who publishes in it. */
export function useDetails(catalog: string) {
  const client = useClient()
  return useQuery({
    queryKey: CATALOGS_QUERY_KEY.DETAILS(catalog),
    queryFn: () => readDetails(client, catalog),
  })
}

/** What a directory or a blocklist lists. */
export function useEntries(catalog: string) {
  const client = useClient()
  return useQuery({
    queryKey: CATALOGS_QUERY_KEY.ENTRIES(catalog),
    queryFn: () => listEntries(client, catalog),
  })
}

/** The files of a locked catalog that wait for approval, while `count` do. */
export function useReview(catalog: string, count: number) {
  const client = useClient()
  return useQuery({
    queryKey: CATALOGS_QUERY_KEY.REVIEW(catalog, count),
    queryFn: () => reviewCatalog(client, catalog),
    enabled: count > 0,
  })
}

/** Approves the files that waited at `version`, or only `files` of them. */
export function useApprove(catalog: string) {
  const client = useClient()
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: ({ version, files }: { version: string; files?: string[]; done: string }) =>
      approveFiles(client, catalog, version, files),
    onSuccess: (_, { done }) => toast.success(done),
    onSettled: () => queryClient.invalidateQueries(),
  })
}

/** Asks to own a catalog: writes the request to a new file and answers with the key that asks. */
export function useRequestOwner(catalog: string) {
  const client = useClient()
  return useMutation({
    mutationFn: (files: OwnerRequestFiles) => requestOwner(client, catalog, files),
  })
}

/** Makes or reads the key this node publishes with in a catalog. */
export function useSignerKey(catalog: string) {
  const client = useClient()
  return useMutation({ mutationFn: () => signerKey(client, catalog) })
}

/** Has the node sign a change to a catalog, and says so with `done`. */
export function useSign() {
  const client = useClient()
  const queryClient = useQueryClient()
  return async <M extends keyof SignedChanges>(
    method: M,
    params: SignedChanges[M],
    done: string,
  ) => {
    try {
      const answer = (await client.call(method, params as never)) as Signed
      toast.success(done)
      return answer
    } finally {
      await queryClient.invalidateQueries()
    }
  }
}
