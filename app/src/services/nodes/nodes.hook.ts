import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query"
import { addNode, chooseNode, chosenNode, listNodes, removeNode } from "./nodes.service"

export const NODES_QUERY_KEY = {
  ALL: ["nodes"] as const,
}

/** The nodes on other machines the app can switch to. */
export function useRemoteNodes() {
  return useQuery({ queryKey: NODES_QUERY_KEY.ALL, queryFn: listNodes, meta: { live: false } })
}

/** Adds a node and switches to it. */
export function useAddNode() {
  return useMutation({
    mutationFn: ({ name, address }: { name: string; address: string }) => addNode(name, address),
    onSuccess: (node) => chooseNode(node.url),
  })
}

/** Removes a node, and switches to this one when it was shown. */
export function useRemoveNode() {
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: removeNode,
    onSuccess: (_removed, url) => {
      if (chosenNode() === url) chooseNode(null)
      else void queryClient.invalidateQueries({ queryKey: NODES_QUERY_KEY.ALL })
    },
  })
}
