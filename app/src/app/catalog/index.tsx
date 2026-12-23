import { useState } from "react"
import { useTranslation } from "react-i18next"
import { useNavigate, useParams } from "react-router"
import { FileActions } from "@/components/FileActions"
import { PieceGrid } from "@/components/PieceGrid"
import { SpaceSlider, nearestStop } from "@/components/SpaceSlider"
import {
  ActionButton,
  Button,
  Loading,
  Modal,
  Page,
  Panel,
  PanelTitle,
  Problem,
  Table,
  Toggle,
  td,
  th,
} from "@/components/ui"
import { ROUTER } from "@/config/router"
import { useCopy } from "@/hooks/useCopy"
import { useFiles, useUnfollow } from "@/services/catalogs/catalogs.hook"
import type { StoredFile } from "@/services/catalogs/catalogs.type"
import { useCheckStatus, useNode, useStatus } from "@/services/node/node.hook"
import type { Catalog } from "@/services/node/node.type"
import { optionValue, useOptions, useSetOptions } from "@/services/options/options.hook"
import { catalogName } from "@/utils/catalog"
import { license, size } from "@/utils/format"
import { health } from "@/utils/health"
import { isChanging } from "@/utils/options"
import { About } from "./components/About"
import { Entries } from "./components/Entries"
import { FileHealth } from "./components/FileHealth"
import { Holders } from "./components/Holders"
import { Waiting } from "./components/Waiting"
import { RemoveFileDialog } from "./components/dialogs"

export default function CatalogPage() {
  const { t } = useTranslation()
  const { id = "" } = useParams()
  const { overview } = useNode()
  const copy = useCopy()
  const catalog = overview.catalogs.find((c) => c.id === id)
  const [leaving, setLeaving] = useState(false)
  const back = { to: ROUTER.CATALOGS, text: t("catalogs.title") }
  if (!catalog) {
    return (
      <Page title={t("catalog.notFollowed")} back={back}>
        <p className='text-muted'>{t("catalog.notFollowedText", { id })}</p>
      </Page>
    )
  }
  return (
    <Page
      key={id}
      title={catalogName(catalog, id)}
      back={back}
      note={catalog.published ? t("catalog.signedHere") : t("catalog.signedByPublisher")}
      actions={
        <>
          <Button onClick={() => copy(id, t("catalog.idCopied"))}>{t("catalog.copyId")}</Button>
          {catalog.followed && (
            <Button onClick={() => setLeaving(true)}>{t("catalog.unfollow")}</Button>
          )}
        </>
      }
    >
      <div className='flex flex-wrap gap-2.5'>
        <LivePieces catalog={catalog} />
        {catalog.followed && <YourPart catalog={catalog} />}
      </div>
      <Waiting catalog={catalog} />
      <FileHealth catalog={catalog} />
      <Holders catalog={catalog} />
      <About catalog={catalog} />
      {catalog.kind === "content" && <Files catalog={catalog} />}
      {(catalog.kind === "directory" || catalog.kind === "blocklist") && (
        <Entries catalog={catalog} kind={catalog.kind} />
      )}
      {leaving && <LeaveDialog catalog={catalog} close={() => setLeaving(false)} />}
    </Page>
  )
}

function LivePieces({ catalog }: { catalog: Catalog }) {
  const { t } = useTranslation()
  const status = useStatus(catalog.id).data
  const check = useCheckStatus()
  const weakest = status?.weakest
  let title = t("catalog.pieces.asking")
  let text = t("catalog.pieces.askingText")
  if (catalog.kind !== "content") {
    title = catalog.kind
      ? t("catalog.pieces.entries", { count: catalog.entries })
      : t("catalog.pieces.waiting")
    text = catalog.kind ? t("catalog.pieces.noPieces") : t("catalog.pieces.waitingText")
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
        <Loading text={t("common.loadingSettings")} />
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

function Files({ catalog }: { catalog: Catalog }) {
  const { t } = useTranslation()
  const pages = useFiles(catalog.id)
  if (pages.error) return <Problem>{pages.error.message}</Problem>
  if (!pages.data) {
    return (
      <Panel>
        <Loading text={t("catalog.files.loading")} />
      </Panel>
    )
  }
  const files = pages.data.pages.flatMap((page) => page.files)
  return (
    <Panel>
      <PanelTitle note={t("catalog.files.count", { count: catalog.entries })}>
        {t("catalog.files.title")}
      </PanelTitle>
      {files.length === 0 ? (
        <p className='text-muted'>{t("catalog.files.none")}</p>
      ) : (
        <Table minWidth={760} label={t("catalog.files.title")}>
          <thead>
            <tr>
              <th scope='col' className={`${th} w-[38%]`}>
                {t("explore.column.file")}
              </th>
              <th scope='col' className={th}>
                {t("explore.column.license")}
              </th>
              <th scope='col' className={`${th} text-right`}>
                {t("explore.column.size")}
              </th>
              <th scope='col' className={th}>
                {t("catalog.files.where")}
              </th>
              <th scope='col' className={`${th} text-right`}>
                {t("explore.column.read")}
              </th>
            </tr>
          </thead>
          <tbody>
            {files.map((file) => (
              <FileRow key={file.content} file={file} catalog={catalog} />
            ))}
          </tbody>
        </Table>
      )}
      {pages.hasNextPage && (
        <div className='mt-3'>
          <Button loading={pages.isFetchingNextPage} onClick={() => void pages.fetchNextPage()}>
            {t("catalog.files.more")}
          </Button>
        </div>
      )}
    </Panel>
  )
}

function FileRow({ file, catalog }: { file: StoredFile; catalog: Catalog }) {
  const { t } = useTranslation()
  const [removing, setRemoving] = useState(false)
  return (
    <tr>
      <th scope='row' className={`${td} text-left font-semibold wrap-anywhere`}>
        {file.path}
      </th>
      <td className={td}>{license(file.license)}</td>
      <td className={`${td} text-right whitespace-nowrap tabular-nums`}>{size(file.size)}</td>
      <td className={`${td} text-muted`}>{t(`catalog.files.held.${file.held}`)}</td>
      <td className={`${td} text-right`}>
        <span className='inline-flex gap-1.5'>
          <FileActions content={file.content} path={file.path} />
          {catalog.published && (
            <Button onClick={() => setRemoving(true)}>{t("catalog.remove.open")}</Button>
          )}
        </span>
        {removing && (
          <RemoveFileDialog catalog={catalog.id} file={file} close={() => setRemoving(false)} />
        )}
      </td>
    </tr>
  )
}

function LeaveDialog({ catalog, close }: { catalog: Catalog; close: () => void }) {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const unfollow = useUnfollow()
  return (
    <Modal
      title={t("catalog.leave.title", { name: catalogName(catalog, catalog.id) })}
      close={close}
    >
      <p className='mb-4'>{t("catalog.leave.text", { space: size(catalog.quota) })}</p>
      <div className='flex justify-end gap-2'>
        <Button onClick={close}>{t("catalog.leave.keep")}</Button>
        <ActionButton
          look='danger'
          action={async () => {
            await unfollow.mutateAsync({ catalog: catalog.id, done: t("catalog.leave.done") })
            navigate(ROUTER.CATALOGS)
          }}
        >
          {t("catalog.unfollow")}
        </ActionButton>
      </div>
    </Modal>
  )
}
