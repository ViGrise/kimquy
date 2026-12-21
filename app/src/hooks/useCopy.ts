import { useCallback } from "react"
import toast from "react-hot-toast"
import { useTranslation } from "react-i18next"

/** Copies text, and says so with `done`. */
export function useCopy() {
  const { t } = useTranslation()
  return useCallback(
    (text: string, done: string) =>
      navigator.clipboard.writeText(text).then(
        () => void toast.success(done),
        () => void toast.error(t("common.copyFailed")),
      ),
    [t],
  )
}
