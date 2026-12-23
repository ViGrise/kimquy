import { useQueryClient } from "@tanstack/react-query"
import { useClient } from "@/providers/ClientProvider"
import type { Order } from "@/services/uploads/uploads.type"
import { useUploadStore } from "@/stores/useUploadStore"

/** Sends files of this computer to the node, while the person goes on with other pages. */
export function useUpload() {
  const client = useClient()
  const queryClient = useQueryClient()
  const start = useUploadStore((state) => state.start)
  return (order: Order) => start(client, order, () => void queryClient.invalidateQueries())
}
