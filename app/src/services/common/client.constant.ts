/** How often a page that gets no events from the node looks again, in milliseconds. */
export const LOOK_AGAIN = 15_000

/** How often a page that gets them looks again, for what no event tells, in milliseconds. */
export const LOOK_AGAIN_TOLD = 60_000

/** The event the desktop app sends when the node's state changes or it did something. */
export const NODE_CHANGED_EVENT = "node-changed"
