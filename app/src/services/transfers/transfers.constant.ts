import type { TransferKind } from "./transfers.type"

/** How often the transfers are asked while their page shows, in milliseconds. */
export const LIVE_POLL = 1000

/** How often they are asked for the count in the sidebar. */
export const COUNT_POLL = 10_000

export const KINDS: TransferKind[] = ["downloading", "healing", "serving", "seeding"]
