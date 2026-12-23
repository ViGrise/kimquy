import { useCallback } from "react"
import { useTranslation } from "react-i18next"
import { useBeforeUnload, useBlocker } from "react-router"
import { Button, Modal } from "@/components/ui"
import { useDrafts } from "@/hooks/useDrafts"

/** Asks before a person leaves what they typed and did not save. */
export function UnsavedGuard() {
  const { t } = useTranslation()
  const { drafts, clear } = useDrafts()
  const names = [...Object.keys(drafts.options), ...(drafts.file ? [t("settings.file.label")] : [])]
  const unsaved = names.length > 0
  const blocker = useBlocker(
    ({ currentLocation, nextLocation }) =>
      unsaved && currentLocation.pathname !== nextLocation.pathname,
  )
  useBeforeUnload(
    useCallback(
      (event) => {
        if (unsaved) event.preventDefault()
      },
      [unsaved],
    ),
  )
  if (blocker.state !== "blocked") return null
  return (
    <Modal title={t("settings.leave.title")} close={blocker.reset}>
      <p className='wrap-anywhere'>{t("settings.leave.text", { names: names.join(", ") })}</p>
      <div className='mt-4 flex flex-wrap justify-end gap-2'>
        <Button
          look='danger'
          onClick={() => {
            clear()
            blocker.proceed()
          }}
        >
          {t("settings.leave.leave")}
        </Button>
        <Button look='main' onClick={blocker.reset}>
          {t("settings.leave.stay")}
        </Button>
      </div>
    </Modal>
  )
}
