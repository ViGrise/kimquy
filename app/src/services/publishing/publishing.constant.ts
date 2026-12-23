/** The licenses offered when publishing, with the key of their name for people. */
export const LICENSES = [
  "CC0-1.0",
  "CC-BY-4.0",
  "CC-BY-SA-4.0",
  "CC-BY-NC-4.0",
  "public-domain",
  "Apache-2.0",
  "MIT",
  "LicenseRef-own-work",
] as const

/** The license chosen first when publishing a file. */
export const DEFAULT_LICENSE = "CC-BY-4.0"

/** How many names of a folder's files a note shows. */
export const NAMES_SHOWN = 5

/** How often a page that shows the publish folders asks for them again, in milliseconds. */
export const FOLDERS_AGAIN = 10_000

/** The same for a page that only tells what is wrong with them. */
export const FOLDERS_CHECKED = 60_000
