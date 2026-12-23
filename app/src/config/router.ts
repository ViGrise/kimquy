import type { IconName } from "@/components/ui"

export enum ROUTER {
  OVERVIEW = "/",
  OVERVIEW_ALIAS = "/overview",
  EXPLORE = "/explore",
  CATALOG = "/catalog/:id",
  CATALOG_TAB = "/catalog/:id/:tab",
  CATALOGS = "/catalogs",
  FILES = "/files",
  TRANSFERS = "/transfers",
  /** Leads to the catalogs, whose pages publish. */
  PUBLISHING = "/publishing",
  NETWORK = "/network",
  NETWORK_TAB = "/network/:tab",
  TERMINAL = "/terminal",
  SETTINGS = "/settings",
  SETTINGS_TAB = "/settings/:tab",
  NOT_FOUND = "*",
}

/** The parts of a catalog's page after its overview. */
export type CatalogTab = "files" | "holders" | "folders" | "about"

/** The path of a catalog's page, or of one of its parts. */
export const catalogPath = (id: string, tab?: CatalogTab) =>
  tab
    ? ROUTER.CATALOG_TAB.replace(":id", id).replace(":tab", tab)
    : ROUTER.CATALOG.replace(":id", id)

/** A folder on the page of files: `path` below the folder at the full path `root`. */
export const filesPath = (root: string, path = "") =>
  `${ROUTER.FILES}?${new URLSearchParams({ root, ...(path && { path }) })}`

/** The parts of the network page after its overview. */
export type NetworkTab = "invites" | "contacts" | "relays"

export const networkPath = (tab: NetworkTab) => ROUTER.NETWORK_TAB.replace(":tab", tab)

/** A tab of the settings page, or a group of options in one. */
export const settingsPath = (tab: string) => ROUTER.SETTINGS_TAB.replace(":tab", tab)

/** The transfers of one peer, by its public key or IP address. */
export const peerTransfersPath = (peer: string) =>
  `${ROUTER.TRANSFERS}?${new URLSearchParams({ with: peer })}`

export interface NavItem {
  to: ROUTER
  /** The i18n key of its name. */
  name: string
  icon: IconName
  /** Routes whose pages show this item as the current one. */
  also?: ROUTER[]
  /** Shown only when the node offers a terminal. */
  terminal?: boolean
}

/** The pages in the sidebar, in order. */
export const NAV: NavItem[] = [
  { to: ROUTER.OVERVIEW, name: "layout.nav.overview", icon: "grid", also: [ROUTER.OVERVIEW_ALIAS] },
  { to: ROUTER.EXPLORE, name: "layout.nav.explore", icon: "search" },
  {
    to: ROUTER.CATALOGS,
    name: "layout.nav.catalogs",
    icon: "list",
    also: [ROUTER.CATALOG, ROUTER.CATALOG_TAB],
  },
  { to: ROUTER.FILES, name: "layout.nav.files", icon: "folder" },
  { to: ROUTER.TRANSFERS, name: "layout.nav.transfers", icon: "transfer" },
  { to: ROUTER.NETWORK, name: "layout.nav.network", icon: "nodes", also: [ROUTER.NETWORK_TAB] },
  { to: ROUTER.TERMINAL, name: "layout.nav.terminal", icon: "terminal", terminal: true },
  { to: ROUTER.SETTINGS, name: "layout.nav.settings", icon: "gear", also: [ROUTER.SETTINGS_TAB] },
]
