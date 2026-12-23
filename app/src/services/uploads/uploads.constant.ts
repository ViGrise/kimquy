/** Bytes of a piece at first, well below what common proxies let through. */
export const PIECE = 8 * 1024 * 1024

/** The smallest piece, for proxies that take little and lines that break often. */
export const SMALLEST_PIECE = 256 * 1024

/** How many files are compared with what the node has in one call. */
export const CHECKED_AT_ONCE = 1000

/** How many files are sent side by side. */
export const SIDE_BY_SIDE = 3

/** Files, and bytes, that the node publishes in one version of a catalog. */
export const BATCH_FILES = 100
export const BATCH_BYTES = 1024 ** 3

/** The pause before asking a node again that did not answer, in milliseconds; it doubles up to the longest. */
export const PAUSE = 1000
export const LONGEST_PAUSE = 30_000

/** How often a page asks whether the node published the files, in milliseconds. */
export const JOB_AGAIN = 1000
