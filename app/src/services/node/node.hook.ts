import {
  keepPreviousData,
  useMutation,
  useQueries,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query"
import { useCallback, useEffect, useRef } from "react"
import { useClient } from "@/providers/ClientProvider"
import { useGlobalStore } from "@/stores/useGlobalStore"
import {
  MAP_POLL,
  NAMES_POLL,
  SEEDS_AGE,
  STARTING_POLL,
  STATUS_AGE,
  STATUS_ROUND,
} from "./node.constant"
import {
  getNames,
  getNetworkMap,
  getOverview,
  getSeeds,
  getState,
  getStatus,
  restartNode,
  startNode,
} from "./node.service"
import type { Catalog, Status } from "./node.type"

const NO_NAMES: Record<string, string> = {}

export const NODE_QUERY_KEY = {
  STATE: ["node", "state"] as const,
  OVERVIEW: ["node", "overview"] as const,
  MAP: ["node", "map"] as const,
  SEEDS: ["node", "seeds"] as const,
  NAMES: ["node", "names"] as const,
  STATUS: (catalog: string) => ["node", "status", catalog] as const,
}

/** What the node is doing, asked often while it starts. */
export function useNodeState() {
  const client = useClient()
  return useQuery({
    queryKey: NODE_QUERY_KEY.STATE,
    queryFn: () => getState(client),
    refetchInterval: (query) =>
      query.state.data?.node.state === "running" ? false : STARTING_POLL,
  })
}

/** The nodes to draw on the map, by the second while it shows what moves. */
export function useNetworkMap(live: boolean) {
  const client = useClient()
  return useQuery({
    queryKey: NODE_QUERY_KEY.MAP,
    queryFn: () => getNetworkMap(client),
    refetchInterval: live ? MAP_POLL.live : MAP_POLL.still,
    meta: { live: false },
  })
}

/** What the nodes this node knows call themselves, by public key. */
export function useNodeNames(): Record<string, string> {
  const client = useClient()
  const names = useQuery({
    queryKey: NODE_QUERY_KEY.NAMES,
    queryFn: () => getNames(client),
    staleTime: NAMES_POLL.more,
    refetchInterval: (query) => (query.state.data?.more ? NAMES_POLL.more : NAMES_POLL.still),
    meta: { live: false },
  })
  return names.data?.names ?? NO_NAMES
}

/** The seeds of the node, each asked whether it is there. */
export function useSeeds() {
  const client = useClient()
  return useQuery({
    queryKey: NODE_QUERY_KEY.SEEDS,
    queryFn: () => getSeeds(client),
    staleTime: SEEDS_AGE,
    meta: { live: false },
  })
}

/** Asks the seeds now, and tells whether the node of `invite` answered. */
export function useCheckSeed() {
  const client = useClient()
  const queryClient = useQueryClient()
  return useCallback(
    async (invite: string) => {
      // A round that began before the invite was added does not know it.
      await queryClient.cancelQueries({ queryKey: NODE_QUERY_KEY.SEEDS })
      const seeds = await queryClient.fetchQuery({
        queryKey: NODE_QUERY_KEY.SEEDS,
        queryFn: () => getSeeds(client),
        staleTime: 0,
      })
      const found = seeds.find((one) => one.seed === invite)
      return found?.nodes.some((node) => node.answered) ?? false
    },
    [client, queryClient],
  )
}

/** The node at a glance, kept on screen while the node restarts. */
export function useOverview(running: boolean) {
  const client = useClient()
  return useQuery({
    queryKey: NODE_QUERY_KEY.OVERVIEW,
    queryFn: () => getOverview(client),
    enabled: running,
    placeholderData: keepPreviousData,
  })
}

/** A catalog that was not checked whole yet has more to tell in the next round. */
const statusAge = ({ state }: { state: { data?: Status } }) =>
  state.data && state.data.checked < state.data.files ? 0 : STATUS_AGE

const statusQuery = (client: ReturnType<typeof useClient>, catalog: string) => ({
  queryKey: NODE_QUERY_KEY.STATUS(catalog),
  queryFn: () => getStatus(client, catalog),
  staleTime: statusAge,
  // A status asks every holder, so an event of the node does not ask again.
  meta: { live: false },
})

/** The status of a catalog, as far as it was asked. */
export function useStatus(catalog: string) {
  const client = useClient()
  return useQuery({ ...statusQuery(client, catalog), enabled: false })
}

/** Asks for the status of `catalog` now. */
export function useCheckStatus() {
  const client = useClient()
  const queryClient = useQueryClient()
  return useCallback(
    (catalog: string) =>
      queryClient.fetchQuery({ ...statusQuery(client, catalog), staleTime: 0 }).then(() => {}),
    [client, queryClient],
  )
}

/**
 * Keeps the status of each content catalog: asks for one when it is older
 * than STATUS_AGE or the catalog's entries changed, one catalog at a time,
 * so a node with many catalogs is not asked for all at once.
 */
export function useStatusRounds(catalogs: Catalog[]) {
  const client = useClient()
  const queryClient = useQueryClient()
  // The entries of each catalog when its status was last asked.
  const asked = useRef(new Map<string, number>())
  const due = catalogs
    .filter((c) => c.kind === "content")
    .map((c) => `${c.id}:${c.entries}`)
    .join(" ")
  useEffect(() => {
    let stopped = false
    const check = async () => {
      for (const [id = "", text = ""] of due.split(" ").map((c) => c.split(":"))) {
        if (stopped) return
        if (!id) continue
        const entries = Number(text)
        const changed = asked.current.has(id) && asked.current.get(id) !== entries
        asked.current.set(id, entries)
        // A catalog whose status fails is asked again when it is due.
        await queryClient
          .fetchQuery({ ...statusQuery(client, id), staleTime: changed ? 0 : statusAge })
          .catch(() => {})
      }
    }
    void check()
    const timer = window.setInterval(check, STATUS_ROUND)
    return () => {
      stopped = true
      window.clearInterval(timer)
    }
  }, [due, client, queryClient])
}

/** The statuses asked so far, by catalog. */
export function useStatuses(catalogs: Catalog[]): Record<string, Status | undefined> {
  const client = useClient()
  const statuses = useQueries({
    queries: catalogs.map((c) => ({ ...statusQuery(client, c.id), enabled: false })),
  })
  return Object.fromEntries(catalogs.map((c, i) => [c.id, statuses[i]?.data]))
}

export function useStartNode() {
  const client = useClient()
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: () => startNode(client),
    onSettled: () => queryClient.invalidateQueries({ queryKey: NODE_QUERY_KEY.STATE }),
  })
}

/** Stops the node and starts it again with its settings file as it is now. */
export function useRestartNode() {
  const client = useClient()
  const queryClient = useQueryClient()
  const clearWaiting = useGlobalStore((state) => state.clearWaiting)
  return useMutation({
    mutationFn: () => restartNode(client),
    onSuccess: clearWaiting,
    onSettled: () => queryClient.invalidateQueries({ queryKey: NODE_QUERY_KEY.STATE }),
  })
}

/**
 * The state and overview of a node that answers. The app's layout shows the
 * pages only once both are there.
 */
export function useNode() {
  const state = useNodeState().data
  const overview = useOverview(state?.node.state === "running").data
  if (!state || !overview) throw new Error("the node has not answered yet")
  return { state, overview }
}
