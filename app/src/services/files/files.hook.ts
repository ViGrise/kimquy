import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from "@tanstack/react-query"
import toast from "react-hot-toast"
import { useTranslation } from "react-i18next"
import { useClient } from "@/providers/ClientProvider"
import {
  deleteFiles,
  listFiles,
  listRoots,
  makeFolder,
  measureFiles,
  moveFiles,
  renameFile,
} from "./files.service"
import type { FolderPlace, NotDone } from "./files.type"

export const FILES_QUERY_KEY = {
  ROOTS: ["files", "roots"] as const,
  FOLDER: (root: string, path: string) => ["files", "folder", root, path] as const,
  MEASURED: (root: string, paths: string[]) => ["files", "measured", root, paths] as const,
}

/** The folders whose files the person may manage. */
export function useFileRoots() {
  const client = useClient()
  return useQuery({ queryKey: FILES_QUERY_KEY.ROOTS, queryFn: () => listRoots(client) })
}

/** What the folder at `path` in `root` holds, a page at a time. */
export function useFileListing(root: string, path: string) {
  const client = useClient()
  return useInfiniteQuery({
    queryKey: FILES_QUERY_KEY.FOLDER(root, path),
    queryFn: ({ pageParam }) => listFiles(client, root, path, pageParam),
    initialPageParam: 0,
    getNextPageParam: (page) => page.next ?? undefined,
    retry: false,
  })
}

/** How much is below `paths`, counted afresh each time it is asked. */
export function useMeasured(root: string, paths: string[], enabled: boolean) {
  const client = useClient()
  return useQuery({
    queryKey: FILES_QUERY_KEY.MEASURED(root, paths),
    queryFn: () => measureFiles(client, root, paths),
    enabled,
    staleTime: Infinity,
    gcTime: 0,
    retry: false,
    meta: { live: false },
  })
}

export function useMakeFolder() {
  const client = useClient()
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: ({ root, path }: { root: string; path: string; done: string }) =>
      makeFolder(client, root, path),
    onSuccess: (_made, { done }) => toast.success(done),
    onSettled: () => queryClient.invalidateQueries(),
  })
}

export function useRenameFile() {
  const client = useClient()
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: ({
      root,
      path,
      name,
    }: {
      root: string
      path: string
      name: string
      done: string
    }) => renameFile(client, root, path, name),
    onSuccess: (_renamed, { done }) => toast.success(done),
    onSettled: () => queryClient.invalidateQueries(),
  })
}

/** Tells how a job ended, also when the dialog that began it is closed. */
function useEnded() {
  const { t } = useTranslation()
  return (left: NotDone[], { done }: { done: string }) =>
    left.length > 0 ? toast.error(t("files.someFailed")) : toast.success(done)
}

interface FileJob {
  root: string
  paths: string[]
  done: string
}

export function useMoveFiles() {
  const client = useClient()
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: ({ root, paths, to }: FileJob & { to: FolderPlace }) =>
      moveFiles(client, root, paths, to),
    onSuccess: useEnded(),
    onSettled: () => queryClient.invalidateQueries(),
  })
}

export function useDeleteFiles() {
  const client = useClient()
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: ({ root, paths }: FileJob) => deleteFiles(client, root, paths),
    onSuccess: useEnded(),
    onSettled: () => queryClient.invalidateQueries(),
  })
}
