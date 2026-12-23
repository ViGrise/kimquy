import type { Client } from "@/services/common/client.type"
import type { FileTransfer, Flow, TransferDetails } from "./transfers.type"

export const listTransfers = (client: Client): Promise<FileTransfer[]> =>
  client.call("fileTransfers", undefined)

export const getTransfer = (
  client: Client,
  content: string,
  flow: Flow,
): Promise<TransferDetails | null> => client.call("fileTransfer", { content, flow })
