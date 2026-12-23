import type { ReactNode } from "react"
import { IconLabel, type IconName } from "@/components/ui"

export const CATALOG_ICON: IconName = "list"

/** The name of a catalog, or a link with it, after the icon of catalogs. */
export const CatalogLabel = ({ size, children }: { size?: number; children: ReactNode }) => (
  <IconLabel icon={CATALOG_ICON} size={size}>
    {children}
  </IconLabel>
)
