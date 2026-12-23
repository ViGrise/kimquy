/** Space suggested for a catalog that is followed: 5 GB. */
export const SUGGESTED_SPACE = 5e9

/** What a catalog may list. */
export const KINDS = ["content", "directory", "blocklist"] as const

/** Why a file is removed or blocked, the most common first. */
export const REASONS = ["error", "copyright", "legal", "superseded", "other"] as const

/** An address as the field for complaints shows it while it is empty. */
export const CONTACT_EXAMPLE = "contact@example.org"
