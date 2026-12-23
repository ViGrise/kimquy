import type { Client } from "@/services/common/client.type"
import type { FileTransfer, Flow, TransferDetails } from "./transfers.type"

/** The files on their way, or only those of the peer `peer`. */
export const listTransfers = (client: Client, peer?: string): Promise<FileTransfer[]> =>
  client.call("fileTransfers", { with: peer })

export const getTransfer = (
  client: Client,
  content: string,
  flow: Flow,
): Promise<TransferDetails | null> => client.call("fileTransfer", { content, flow })
