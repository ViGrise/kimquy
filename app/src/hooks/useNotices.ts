import { useEffect } from "react"
import { useTranslation } from "react-i18next"
import { useClient } from "@/providers/ClientProvider"
import type { Overview } from "@/services/node/node.type"
import { useNoticeStore } from "@/stores/useNoticeStore"
import { catalogName } from "@/utils/catalog"

/** How long the person is not told again of the same catalog, in milliseconds. */
const QUIET = 7 * 24 * 60 * 60 * 1000

/**
 * Tells through the system when a catalog of the node is short of holders and
 * when a new release is out. The app is in the background most of the time,
 * where nobody sees its pages.
 */
export function useNotices(overview: Overview | undefined) {
  const { t } = useTranslation()
  const { system } = useClient()
  useEffect(() => {
    if (!system || !overview) return
    const tell = (title: string, text: string) => void system.notify(title, text).catch(() => {})
    const { weak, release, change } = useNoticeStore.getState()
    const now = Date.now()
    const recent = Object.entries(weak).filter(([, at]) => now - at < QUIET)
    const told = Object.fromEntries(recent)
    const fresh = overview.weak.filter((one) => !(one.catalog in told))
    for (const { catalog, holders, needed, belowTarget, needsSource } of fresh) {
      const listed = overview.catalogs.find((one) => one.id === catalog)
      const name = catalogName(listed, catalog)
      if (needsSource > 0) {
        tell(
          t("overview.attention.lostTitle", { name, count: needsSource }),
          t("overview.attention.lostText"),
        )
      } else if (holders < needed) {
        tell(
          t("overview.attention.holdersTitle", { name, holders, all: needed }),
          t("overview.attention.shareText"),
        )
      } else {
        tell(
          t("overview.attention.rebuildingTitle", { name, count: belowTarget }),
          t("overview.attention.rebuildingText"),
        )
      }
      told[catalog] = now
    }
    const { newerRelease } = overview
    const news = newerRelease !== null && newerRelease !== release
    if (news) {
      tell(t("overview.release.title", { version: newerRelease }), t("overview.release.open"))
    }
    if (fresh.length > 0 || news) change({ weak: told, release: newerRelease ?? release })
  }, [overview, system, t])
}
