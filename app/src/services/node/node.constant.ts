/** How old a catalog's status may be before it is asked again: it asks every holder. */
export const STATUS_AGE = 10 * 60_000

/** How often the statuses that are due are looked for, in milliseconds. */
export const STATUS_ROUND = 60_000

/** How often the state of a node that is not running is asked, in milliseconds. */
export const STARTING_POLL = 1000
