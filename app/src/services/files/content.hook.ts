import { useQuery } from "@tanstack/react-query"

/** The bytes of a file while it is shown; they leave memory with it. */
export function useFileContent(id: string, read: () => Promise<Blob>) {
  return useQuery({
    queryKey: ["fileContent", id],
    queryFn: read,
    staleTime: Number.POSITIVE_INFINITY,
    gcTime: 0,
    retry: false,
    meta: { live: false },
  })
}
