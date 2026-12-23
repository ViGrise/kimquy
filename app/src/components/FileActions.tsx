import toast from "react-hot-toast"
import { useTranslation } from "react-i18next"
import { ActionButton } from "@/components/ui"
import { useClient } from "@/providers/ClientProvider"
import { fileName } from "@/utils/format"

/** Types the desktop app opens; others could run as a program or a page. */
const VIEWED =
  /\.(pdf|epub|txt|md|csv|json|jpe?g|png|gif|webp|tiff?|bmp|heic|mp3|m4a|ogg|opus|flac|wav|mp4|m4v|mov|webm|mkv)$/i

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
      {VIEWED.test(name) && (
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
