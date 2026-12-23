import { useState } from "react"
import { useTranslation } from "react-i18next"
import { Button } from "@/components/ui"
import { useClient } from "@/providers/ClientProvider"
import type { PathKind } from "@/services/paths/paths.type"
import { BrowseDialog } from "./BrowseDialog"

/**
 * Picks a path on the node's machine: with the dialog of the system where the
 * node runs on this computer, and with one that shows the folders of the
 * node's machine elsewhere.
 */
export function PathPicker({
  kind,
  value,
  change,
  name = "",
}: {
  kind: PathKind
  value: string
  change: (path: string) => void
  /** The name a new file gets unless the person writes another. */
  name?: string
}) {
  const { t } = useTranslation()
  const { pick } = useClient()
  const [open, setOpen] = useState(false)
  return (
    <>
      <Button
        className='shrink-0'
        onClick={async () => {
          if (!pick) return setOpen(true)
          const path = await pick(kind, value.trim() || name)
          if (path) change(path)
        }}
      >
        {t("publishing.path.browse")}
      </Button>
      {open && (
        <BrowseDialog
          kind={kind}
          from={value.trim()}
          name={name}
          close={() => setOpen(false)}
          choose={(path) => {
            change(path)
            setOpen(false)
          }}
        />
      )}
    </>
  )
}
