import type { Client } from "@/services/common/client.type"
import type { Changed } from "@/services/options/options.type"
import type { AppState, NetworkMap, NodeNames, Overview, Seed, Status } from "./node.type"

export const getState = (client: Client): Promise<AppState> => client.call("state", undefined)

export const getOverview = (client: Client): Promise<Overview> => client.call("overview", undefined)

export const getNetworkMap = (client: Client): Promise<NetworkMap> =>
  client.call("networkMap", undefined)

export const getNames = (client: Client): Promise<NodeNames> => client.call("names", undefined)

export const getSeeds = (client: Client): Promise<Seed[]> => client.call("seeds", undefined)

export const getStatus = (client: Client, catalog: string): Promise<Status> =>
  client.call("status", { catalog })

export const startNode = (client: Client): Promise<void> => client.startNode()

export const restartNode = (client: Client): Promise<Changed> => client.call("restart", undefined)
