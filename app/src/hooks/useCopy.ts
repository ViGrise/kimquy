import { useCallback } from "react"
import toast from "react-hot-toast"
import { useTranslation } from "react-i18next"

/** Copies through a selection, which browsers allow on pages served without HTTPS, too. */
function copySelected(text: string): boolean {
  const field = document.createElement("textarea")
  field.value = text
  field.readOnly = true
  field.className = "fixed top-0 opacity-0"
  // An open dialog keeps the focus to itself, so the field goes inside it.
  const parent = document.activeElement?.closest("[role=dialog]") ?? document.body
  parent.append(field)
  const focused = document.activeElement
  field.select()
  const copied = document.execCommand("copy")
  field.remove()
  if (focused instanceof HTMLElement) focused.focus()
  return copied
}

async function copy(text: string): Promise<boolean> {
  try {
    if (!("clipboard" in navigator)) return copySelected(text)
    await navigator.clipboard.writeText(text)
    return true
  } catch {
    return false
  }
}

/** Copies text, and says so with `done`. */
export function useCopy() {
  const { t } = useTranslation()
  return useCallback(
    async (text: string, done: string) => {
      if (await copy(text)) toast.success(done)
      else toast.error(t("common.copyFailed"))
    },
    [t],
  )
}
