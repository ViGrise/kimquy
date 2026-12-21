import i18n from "@/i18n"
import type { Catalog } from "@/services/node/node.type"

/** The name of a catalog for people, or the start of its ID until its header is known. */
export const catalogName = (catalog: Catalog | undefined, id: string | null) =>
  catalog?.name || (id ? i18n.t("common.catalogById", { id: id.slice(0, 8) }) : "")
