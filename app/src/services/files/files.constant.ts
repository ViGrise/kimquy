/** How often a page asks whether files are moved or deleted, in milliseconds: soon at first, then less often. */
export const FIRST_ASK = 150
export const LAST_ASK = 1000

/** How long a job waits for a node that does not answer, in milliseconds. */
export const PATIENCE = 60_000
