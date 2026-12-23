import toast from "react-hot-toast"
import { useTranslation } from "react-i18next"
import { ActionButton } from "@/components/ui"
import { useClient } from "@/providers/ClientProvider"
import { isViewed } from "@/utils/fileType"
import { fileName } from "@/utils/format"

export function FileActions({ content, path }: { content: string; path: string }) {
  const { t } = useTranslation()
  const client = useClient()
  const name = fileName(path)
  if (!client.desktop) {
    return (
      <ActionButton action={() => client.saveFile(content, name)}>
        {t("common.file.download")}
      </ActionButton>
    )
  }
  return (
    <span className='inline-flex gap-1.5'>
      {isViewed(name) && (
        <ActionButton action={() => client.openFile(content)}>{t("common.file.open")}</ActionButton>
      )}
      <ActionButton
        action={async () => {
          if (!(await client.saveFile(content, name))) return
          toast.success(t("common.file.saved", { name }))
        }}
      >
        {t("common.file.save")}
      </ActionButton>
    </span>
  )
}
