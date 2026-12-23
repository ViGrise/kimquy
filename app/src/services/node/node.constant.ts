/** How old a catalog's status may be before it is asked again: it asks every holder. */
export const STATUS_AGE = 10 * 60_000

/** How often the statuses that are due are looked for, in milliseconds. */
export const STATUS_ROUND = 60_000

/** How often the state of a node that is not running is asked, in milliseconds. */
export const STARTING_POLL = 1000

/** How often the map is asked while it shows what moves, and otherwise, in milliseconds. */
export const MAP_POLL = { live: 1000, still: 30_000 }

/** How old the answers of the seeds may be before each is asked again. */
export const SEEDS_AGE = 60_000

/** How often the names of other nodes are asked while some are to come, and otherwise, in milliseconds. */
export const NAMES_POLL = { more: 2000, still: 60_000 }
