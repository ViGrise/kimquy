import { useState } from "react"
import { useTranslation } from "react-i18next"
import { SpaceSlider } from "@/components/SpaceSlider"
import { ActionButton, Button, Field, Modal } from "@/components/ui"
import { SUGGESTED_SPACE } from "@/services/catalogs/catalogs.constant"
import { useFollow } from "@/services/catalogs/catalogs.hook"
import { readId } from "@/utils/id"

/** Follows a catalog by its ID, or the one given. */
export function FollowButton({
  catalog,
  look,
  text,
}: {
  catalog?: { id: string; name: string }
  look?: "main" | "plain"
  text?: string
}) {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)
  return (
    <>
      <Button look={look} onClick={() => setOpen(true)}>
        {text ?? t("common.follow.open")}
      </Button>
      {open && <FollowDialog catalog={catalog} close={() => setOpen(false)} />}
    </>
  )
}

function FollowDialog({
  catalog,
  close,
}: {
  catalog?: { id: string; name: string }
  close: () => void
}) {
  const { t } = useTranslation()
  const follow = useFollow()
  const [id, setId] = useState(catalog?.id ?? "")
  const [space, setSpace] = useState(SUGGESTED_SPACE)
  const wanted = readId(id)
  return (
    <Modal
      title={
        catalog ? t("common.follow.titleNamed", { name: catalog.name }) : t("common.follow.open")
      }
      close={close}
    >
      <div className='flex flex-col gap-3'>
        {!catalog && (
          <Field
            label={t("common.follow.id")}
            required
            placeholder={t("common.follow.idPlaceholder")}
            value={id}
            onChange={(e) => setId(e.target.value)}
            note={id && !wanted ? t("common.follow.idInvalid") : undefined}
          />
        )}
        <SpaceSlider bytes={space} change={setSpace} />
        {space === 0 && (
          <p className='text-sm text-warn-ink'>
            <strong>{t("common.follow.readOnly")}</strong> {t("common.follow.readOnlyText")}
          </p>
        )}
        <p className='text-sm text-muted'>{t("common.follow.spaceNote")}</p>
        <div className='flex justify-end'>
          <ActionButton
            look='main'
            disabled={!wanted}
            action={async () => {
              if (!wanted) return
              await follow.mutateAsync({
                catalog: wanted,
                space,
                done: t("common.follow.done"),
              })
              close()
            }}
          >
            {t("common.follow.submit")}
          </ActionButton>
        </div>
      </div>
    </Modal>
  )
}
