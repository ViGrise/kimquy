import { keepPreviousData, useMutation, useQuery, useQueryClient } from "@tanstack/react-query"
import toast from "react-hot-toast"
import { useChangeNotice } from "@/hooks/useChangeNotice"
import { useClient } from "@/providers/ClientProvider"
import { FOLDERS_AGAIN } from "./publishing.constant"
import {
  addFolder,
  declareLicense,
  listFolders,
  listInside,
  placeFolder,
  publishFile,
  removeFolder,
} from "./publishing.service"
import type { LicenseDeclaration, NewFile, NewFolder } from "./publishing.type"

export const PUBLISHING_QUERY_KEY = {
  FOLDERS: ["publishing", "folders"] as const,
  INSIDE: (folder: string, path: string) => ["publishing", "inside", folder, path] as const,
}

/**
 * The publish folders, with what each holds and what its next scan does. The
 * node walks through them for each answer, so a page asks again only once in
 * `every` milliseconds, and not at all unless `enabled`.
 */
export function useFolders({ enabled = true, every = FOLDERS_AGAIN } = {}) {
  const client = useClient()
  return useQuery({
    queryKey: PUBLISHING_QUERY_KEY.FOLDERS,
    queryFn: () => listFolders(client),
    enabled,
    refetchInterval: every,
    meta: { live: false },
  })
}

/** What `path` in a publish folder holds, with the license of each file. */
export function useFolderInside(folder: string, path: string) {
  const client = useClient()
  return useQuery({
    queryKey: PUBLISHING_QUERY_KEY.INSIDE(folder, path),
    queryFn: () => listInside(client, folder, path),
    placeholderData: keepPreviousData,
    meta: { live: false },
  })
}

export function useDeclareLicense() {
  const client = useClient()
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: ({ declaration }: { declaration: LicenseDeclaration; done: string }) =>
      declareLicense(client, declaration),
    onSuccess: (_declared, { done }) => toast.success(done),
    onSettled: () => queryClient.invalidateQueries(),
  })
}

export function useAddFolder() {
  const client = useClient()
  const queryClient = useQueryClient()
  const notice = useChangeNotice()
  return useMutation({
    mutationFn: ({ folder }: { folder: NewFolder; done: string }) => addFolder(client, folder),
    onSuccess: (changed, { done }) => notice(changed, done),
    onSettled: () => queryClient.invalidateQueries(),
  })
}

export function usePlaceFolder() {
  const client = useClient()
  const queryClient = useQueryClient()
  const notice = useChangeNotice()
  return useMutation({
    mutationFn: ({ path, into }: { path: string; into: string; done: string }) =>
      placeFolder(client, path, into),
    onSuccess: (changed, { done }) => notice(changed, done),
    onSettled: () => queryClient.invalidateQueries(),
  })
}

export function useRemoveFolder() {
  const client = useClient()
  const queryClient = useQueryClient()
  const notice = useChangeNotice()
  return useMutation({
    mutationFn: ({ path }: { path: string; done: string }) => removeFolder(client, path),
    onSuccess: (changed, { done }) => notice(changed, done),
    onSettled: () => queryClient.invalidateQueries(),
  })
}

export function usePublishFile() {
  const client = useClient()
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: ({ file }: { file: NewFile; done: string }) => publishFile(client, file),
    onSuccess: (_published, { done }) => toast.success(done),
    onSettled: () => queryClient.invalidateQueries(),
  })
}
