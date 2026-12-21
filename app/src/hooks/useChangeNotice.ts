import { useCallback } from "react"
import toast from "react-hot-toast"
import { useTranslation } from "react-i18next"
import type { Changed } from "@/services/options/options.type"
import { useGlobalStore } from "@/stores/useGlobalStore"

/** Says what a change of the configuration did, and when it takes effect. */
export function useChangeNotice() {
  const { t } = useTranslation()
  const wait = useGlobalStore((state) => state.wait)
  return useCallback(
    (changed: Changed, done: string) => {
      if (changed.effect === "restartNeeded") {
        wait(changed.restart)
        toast.success(t("common.change.restartNeeded", { done }))
      } else if (changed.effect === "restarting") {
        toast.success(t("common.change.restarting", { done }))
      } else {
        toast.success(done)
      }
    },
    [t, wait],
  )
}
