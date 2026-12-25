import { useState } from "react"
import toast from "react-hot-toast"
import { useTranslation } from "react-i18next"
import { FileViewer } from "@/components/FileViewer"
import { ActionButton, Button } from "@/components/ui"
import { useClient } from "@/providers/ClientProvider"
import { isViewed } from "@/utils/fileType"
import { fileName } from "@/utils/format"
import { viewOf } from "@/utils/viewer"

export function FileActions({
  content,
  path,
  size,
}: {
  content: string
  path: string
  size: number
}) {
  const { t } = useTranslation()
  const client = useClient()
  const name = fileName(path)
  const [shown, setShown] = useState(false)
  if (!client.desktop) {
    const { read } = client
    const view = read && viewOf(path, size)
    return (
      <span className='inline-flex gap-1.5'>
        {view && <Button onClick={() => setShown(true)}>{t("common.file.open")}</Button>}
        <ActionButton action={() => client.saveFile(content, name)}>
          {t("common.file.download")}
        </ActionButton>
        {view && shown && (
          <FileViewer
            id={content}
            path={path}
            view={view}
            read={() => read(content)}
            close={() => setShown(false)}
          />
        )}
      </span>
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
