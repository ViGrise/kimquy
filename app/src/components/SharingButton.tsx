import { useState } from "react"
import { useTranslation } from "react-i18next"
import { Button, Loading, Modal, Problem, Toggle } from "@/components/ui"
import { optionValue, useOptions, useSetOptions } from "@/services/options/options.hook"
import { size } from "@/utils/format"
import { isChanging } from "@/utils/options"

/** Opens what the node shares with others, for every catalog. */
export function SharingButton() {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)
  return (
    <>
      <Button onClick={() => setOpen(true)}>{t("sharing.open")}</Button>
      {open && <SharingDialog close={() => setOpen(false)} />}
    </>
  )
}

function SharingDialog({ close }: { close: () => void }) {
  const { t } = useTranslation()
  const options = useOptions()
  const set = useSetOptions()
  const value = (name: string) => optionValue(options.data, name)
  const cache = value("sharing.cache")
  return (
    <Modal title={t("sharing.title")} close={close}>
      <p className='mb-2 text-sm text-muted'>{t("sharing.note")}</p>
      {options.isPending ? (
        <Loading text={t("common.loadingSettings")} />
      ) : (
        <>
          <Toggle
            label={t("sharing.reads")}
            note={t("sharing.readsNote", { cache: size(typeof cache === "number" ? cache : 0) })}
            on={value("sharing.reads") === true}
            busy={isChanging(set, "sharing.reads")}
            change={(on) =>
              set.mutate({
                options: { "sharing.reads": on },
                done: on ? t("sharing.readsOn") : t("sharing.readsOff"),
              })
            }
          />
          <Toggle
            label={t("sharing.healing")}
            note={t("sharing.healingNote")}
            on={value("healing.enabled") === true}
            busy={isChanging(set, "healing.enabled")}
            change={(on) =>
              set.mutate({
                options: { "healing.enabled": on },
                done: on ? t("sharing.healingOn") : t("sharing.healingOff"),
              })
            }
          />
          <Toggle
            label={t("sharing.bittorrent")}
            note={t("sharing.bittorrentNote")}
            on={value("bittorrent.seed") === true && value("sources.bittorrent.enabled") === true}
            busy={isChanging(set, "bittorrent.seed")}
            change={(on) =>
              set.mutate({
                options: { "bittorrent.seed": on, "sources.bittorrent.enabled": on },
                done: on ? t("sharing.bittorrentOn") : t("sharing.bittorrentOff"),
              })
            }
          />
        </>
      )}
      {set.error && <Problem>{set.error.message}</Problem>}
    </Modal>
  )
}
