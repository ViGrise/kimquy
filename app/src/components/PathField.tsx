import { useTranslation } from "react-i18next"
import { Field } from "@/components/ui"
import { useClient } from "@/providers/ClientProvider"
import type { PathKind } from "@/services/paths/paths.type"
import { PathPicker } from "./PathPicker"

/** A path on the node's machine, typed or picked. */
export function PathField({
  label,
  kind,
  value,
  change,
  name,
  required,
}: {
  label: string
  kind: PathKind
  value: string
  change: (path: string) => void
  name?: string
  required?: boolean
}) {
  const { t } = useTranslation()
  const { desktop } = useClient()
  return (
    <div className='flex flex-col gap-1'>
      <div className='flex items-end gap-2'>
        <Field
          label={label}
          required={required}
          placeholder={t("publishing.path.placeholder")}
          value={value}
          onChange={(e) => change(e.target.value)}
        />
        <PathPicker kind={kind} value={value} change={change} name={name} />
      </div>
      {!desktop && <span className='text-sm text-muted'>{t("publishing.path.note")}</span>}
    </div>
  )
}
