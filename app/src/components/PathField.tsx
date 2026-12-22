import { useTranslation } from "react-i18next"
import { Button, Field } from "@/components/ui"
import { useClient } from "@/providers/ClientProvider"

/** A path on the node's machine: picked in the app, typed in a browser. */
export function PathField({
  label,
  kind,
  value,
  change,
  name = "",
}: {
  label: string
  kind: "file" | "folder" | "new"
  value: string
  change: (path: string) => void
  name?: string
}) {
  const { t } = useTranslation()
  const client = useClient()
  if (!client.desktop) {
    return (
      <Field
        label={label}
        placeholder={t("publishing.path.placeholder")}
        value={value}
        onChange={(e) => change(e.target.value)}
        note={t("publishing.path.note")}
      />
    )
  }
  return (
    <div className='flex items-end gap-2'>
      <Field label={label} value={value} readOnly placeholder={t("publishing.path.none")} />
      <Button
        onClick={async () => {
          const path = await (kind === "new" ? client.pickNew(name) : client.pick(kind))
          if (path) change(path)
        }}
      >
        {t("publishing.path.choose")}
      </Button>
    </div>
  )
}
