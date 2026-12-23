import type { IconName } from "@/components/ui"

export enum ROUTER {
  OVERVIEW = "/",
  OVERVIEW_ALIAS = "/overview",
  EXPLORE = "/explore",
  CATALOG = "/catalog/:id",
  CATALOGS = "/catalogs",
  TRANSFERS = "/transfers",
  PUBLISHING = "/publishing",
  NETWORK = "/network",
  SETTINGS = "/settings",
  NOT_FOUND = "*",
}

/** The path of a catalog's page. */
export const catalogPath = (id: string) => ROUTER.CATALOG.replace(":id", id)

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
}

/** The pages in the sidebar, in order. */
export const NAV: NavItem[] = [
  { to: ROUTER.OVERVIEW, name: "layout.nav.overview", icon: "grid", also: [ROUTER.OVERVIEW_ALIAS] },
  { to: ROUTER.EXPLORE, name: "layout.nav.explore", icon: "search" },
  { to: ROUTER.CATALOGS, name: "layout.nav.catalogs", icon: "list", also: [ROUTER.CATALOG] },
  { to: ROUTER.TRANSFERS, name: "layout.nav.transfers", icon: "transfer" },
  { to: ROUTER.PUBLISHING, name: "layout.nav.publishing", icon: "folder" },
  { to: ROUTER.NETWORK, name: "layout.nav.network", icon: "nodes" },
  { to: ROUTER.SETTINGS, name: "layout.nav.settings", icon: "gear" },
]
