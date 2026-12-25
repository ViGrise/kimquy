import { useState } from "react"
import { useTranslation } from "react-i18next"
import { PieceGrid } from "@/components/PieceGrid"
import { SpaceSlider, nearestStop } from "@/components/SpaceSlider"
import { ActionButton, Button, Loading, Panel, PanelTitle, Problem, Toggle } from "@/components/ui"
import { useCheckStatus, useStatus } from "@/services/node/node.hook"
import type { Catalog } from "@/services/node/node.type"
import { optionValue, useOptions, useSetOptions } from "@/services/options/options.hook"
import { size } from "@/utils/format"
import { health } from "@/utils/health"
import { isChanging } from "@/utils/options"
import { Entries } from "./Entries"
import { FileHealth } from "./FileHealth"
import { GuestAccess } from "./GuestAccess"
import { Waiting } from "./Waiting"

/** How safe a catalog is, what this node does for it, and what waits for the person. */
export function Overview({ catalog }: { catalog: Catalog }) {
  return (
    <>
      <div className='flex flex-wrap gap-2.5'>
        <LivePieces catalog={catalog} />
        {catalog.followed && <YourPart catalog={catalog} />}
      </div>
      <Waiting catalog={catalog} />
      <FileHealth catalog={catalog} />
      {catalog.kind === "content" && <GuestAccess catalog={catalog} />}
      {(catalog.kind === "directory" || catalog.kind === "blocklist") && (
        <Entries catalog={catalog} kind={catalog.kind} />
      )}
    </>
  )
}

/** The pieces of a group when the publisher chose nothing else, drawn until the holders answer. */
const USUAL_PIECES = 40

function LivePieces({ catalog }: { catalog: Catalog }) {
  const { t } = useTranslation()
  const { data: status, error } = useStatus(catalog.id)
  const check = useCheckStatus()
  const weakest = status?.weakest
  let title = t("catalog.pieces.asking")
  let text = t("catalog.pieces.askingText")
  if (catalog.kind !== "content") {
    title = catalog.kind
      ? t("catalog.pieces.entries", { count: catalog.entries })
      : t("catalog.pieces.waiting")
    text = catalog.kind ? t("catalog.pieces.noPieces") : t("catalog.pieces.waitingText")
  } else if (status && status.files > 0 && !weakest) {
    // It lists files, and no holder told how they are cut into pieces.
    title = t("common.health.unknown")
  } else if (status && !weakest) {
    title = t("catalog.pieces.noFiles")
    text = t("catalog.pieces.noFilesText")
  } else if (status && weakest) {
    const spare = weakest.live - weakest.needed
    title = t("catalog.pieces.live", { live: weakest.live, all: status.piecesPerGroup })
    text =
      spare < 0
        ? t("catalog.pieces.lost", { needed: weakest.needed })
        : spare === 0
          ? t("catalog.pieces.exact")
          : t("catalog.pieces.spare", { needed: weakest.needed, spare })
  }
  const missing = status ? health(status).missing : 0
  return (
    <section className='flex min-w-0 flex-[3_1_460px] flex-col gap-3 bg-forest-900 p-4 text-[#e3eee5]'>
      <div>
        <h2 className='font-display text-xl leading-tight font-bold tracking-[-0.3px] text-white'>
          {title}
        </h2>
        <p className='mt-1 max-w-[60ch]'>{text}</p>
      </div>
      {catalog.kind === "content" && !status && !error && <PieceGrid live={0} all={USUAL_PIECES} />}
      {status && weakest && (
        <>
          <PieceGrid live={weakest.live} all={status.piecesPerGroup} />
          <p className='text-sm wrap-anywhere text-[#c1d6c7]'>
            {[
              t("catalog.pieces.weakest", { path: weakest.path }),
              t("catalog.pieces.square"),
              missing > 0 ? t("catalog.pieces.missing", { count: missing }) : "",
            ]
              .filter(Boolean)
              .join(" ")}
          </p>
        </>
      )}
      {catalog.kind === "content" && status && (
        <div>
          <ActionButton action={() => check(catalog.id)}>{t("catalog.pieces.again")}</ActionButton>
        </div>
      )}
    </section>
  )
}

function YourPart({ catalog }: { catalog: Catalog }) {
  const { t } = useTranslation()
  const options = useOptions(catalog.id)
  const set = useSetOptions(catalog.id)
  const [space, setSpace] = useState(catalog.quota)
  const [shownQuota, setShownQuota] = useState(catalog.quota)
  // A quota changed elsewhere moves the slider, unless the person moved it.
  if (catalog.quota !== shownQuota) {
    setShownQuota(catalog.quota)
    setSpace(catalog.quota)
  }
  const value = (name: string) => optionValue(options.data, name)
  const busy = (name: string) => isChanging(set, name)
  return (
    <Panel className='flex-[2_1_320px]'>
      <PanelTitle note={t("catalog.part.note", { used: size(catalog.used) })}>
        {t("catalog.part.title")}
      </PanelTitle>
      <SpaceSlider bytes={space} change={setSpace} />
      {nearestStop(space) !== nearestStop(catalog.quota) && (
        <div className='mb-2 flex flex-col gap-2'>
          {space < catalog.used && (
            <p className='text-sm text-warn-ink'>{t("catalog.part.lessThanHeld")}</p>
          )}
          <div>
            <Button
              look='main'
              loading={busy("storage.quota")}
              onClick={() =>
                set.mutate({
                  options: { "storage.quota": space },
                  done: t("catalog.part.spaceDone", { space: size(space) }),
                })
              }
            >
              {t("common.save")}
            </Button>
          </div>
        </div>
      )}
      {options.isPending ? (
        <div className='min-h-60'>
          <Loading text={t("common.loadingSettings")} />
        </div>
      ) : (
        <>
          <Toggle
            label={t("catalog.part.whole")}
            note={t("catalog.part.wholeNote")}
            on={value("storage.pin") === "full"}
            busy={busy("storage.pin")}
            change={(on) =>
              set.mutate({
                options: { "storage.pin": on ? "full" : "none" },
                done: on ? t("catalog.part.wholeOn") : t("catalog.part.wholeOff"),
              })
            }
          />
          {!catalog.published && catalog.kind === "content" && (
            <Toggle
              label={t("catalog.part.lock")}
              note={t("catalog.part.lockNote")}
              on={value("updates.lock") === true}
              busy={busy("updates.lock")}
              change={(on) =>
                set.mutate({
                  options: { "updates.lock": on },
                  done: on ? t("catalog.part.lockOn") : t("catalog.part.lockOff"),
                })
              }
            />
          )}
          <Toggle
            label={t("catalog.part.share")}
            note={t("catalog.part.shareNote")}
            on={value("sharing.reads") === true}
            busy={busy("sharing.reads")}
            change={(on) =>
              set.mutate({
                options: { "sharing.reads": on },
                done: on ? t("catalog.part.shareOn") : t("catalog.part.shareOff"),
              })
            }
          />
        </>
      )}
      {set.error && <Problem>{set.error.message}</Problem>}
    </Panel>
  )
}
