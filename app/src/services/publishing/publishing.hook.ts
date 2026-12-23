import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query"
import toast from "react-hot-toast"
import { useChangeNotice } from "@/hooks/useChangeNotice"
import { useClient } from "@/providers/ClientProvider"
import { FOLDERS_AGAIN } from "./publishing.constant"
import { addFolder, listFolders, publishFile, removeFolder } from "./publishing.service"
import type { NewFile, NewFolder } from "./publishing.type"

export const PUBLISHING_QUERY_KEY = {
  FOLDERS: ["publishing", "folders"] as const,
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
