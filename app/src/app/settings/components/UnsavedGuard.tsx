import { useTranslation } from "react-i18next"
import { LeaveGuard } from "@/components/LeaveGuard"
import { useDrafts } from "@/hooks/useDrafts"

/** Asks before a person leaves what they typed and did not save. */
export function UnsavedGuard() {
  const { t } = useTranslation()
  const { drafts, clear } = useDrafts()
  const names = [...Object.keys(drafts.options), ...(drafts.file ? [t("settings.file.label")] : [])]
  return (
    <LeaveGuard
      active={names.length > 0}
      title={t("settings.leave.title")}
      text={t("settings.leave.text", { names: names.join(", ") })}
      leave={t("settings.leave.leave")}
      stay={t("settings.leave.stay")}
      leaving={clear}
    />
  )
}
