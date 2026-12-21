import { useTranslation } from "react-i18next"
import { Link } from "react-router"
import { FollowButton } from "@/components/FollowButton"
import {
  Empty,
  Loading,
  Page,
  Panel,
  PanelTitle,
  Problem,
  Table,
  Toggle,
  buttonClassName,
  td,
  th,
} from "@/components/ui"
import { catalogPath } from "@/config/router"
import { useNode } from "@/services/node/node.hook"
import { optionValue, useOptions, useSetOptions } from "@/services/options/options.hook"
import { catalogName } from "@/utils/catalog"
import { size } from "@/utils/format"
import { isChanging } from "@/utils/options"

/** Colors that tell catalogs apart, also in lightness. */
const COLORS = [
  "#1d4b32",
  "#4b9970",
  "#9ecbaa",
  "#d6a34b",
  "#c96c65",
  "#5a7f9e",
  "#8a6a9e",
  "#93a398",
]

export default function StoragePage() {
  const { t } = useTranslation()
  const { overview, state } = useNode()
  const catalogs = [...overview.catalogs]
    .filter((c) => c.kind === "content" || c.quota > 0)
    .sort((a, b) => b.used - a.used)
  const used = catalogs.reduce((sum, c) => sum + c.used, 0)
  const own = catalogs.filter((c) => c.published).reduce((sum, c) => sum + c.used, 0)
  const given = catalogs.reduce((sum, c) => sum + c.quota, 0)
  // Published files take space beside what is given.
  const all = Math.max(used, given + own, 1)
  const free = Math.max(0, given - (used - own))
  return (
    <Page title={t("storage.title")} note={t("storage.note", { store: state.store })}>
      <Panel>
        <div className='mb-2 flex flex-wrap items-baseline justify-between gap-x-5 gap-y-1'>
          <h2 className='font-display text-xl font-bold tracking-[-0.3px]'>
            {t("storage.held", { used: size(used) })}
          </h2>
          {given > 0 && (
            <span className='text-muted'>
              {t("storage.free", { free: size(free), given: size(given) })}
            </span>
          )}
        </div>
        {catalogs.length === 0 ? (
          <Empty title={t("storage.empty")}>
            <FollowButton look='main' />
          </Empty>
        ) : (
          <>
            <div
              role='img'
              aria-label={t("storage.bar", { used: size(used), count: catalogs.length })}
              className='mb-2 flex h-4 gap-px overflow-hidden bg-empty'
            >
              {catalogs.map((c, i) => (
                <span
                  key={c.id}
                  style={{
                    width: `${(c.used / all) * 100}%`,
                    background: COLORS[i % COLORS.length],
                  }}
                />
              ))}
            </div>
            <Table minWidth={620}>
              <thead>
                <tr>
                  <th scope='col' className={`${th} w-[44%]`}>
                    {t("explore.column.catalog")}
                  </th>
                  <th scope='col' className={`${th} text-right`}>
                    {t("storage.column.held")}
                  </th>
                  <th scope='col' className={`${th} text-right`}>
                    {t("storage.column.given")}
                  </th>
                  <th scope='col' className={`${th} text-right`}>
                    {t("storage.column.space")}
                  </th>
                </tr>
              </thead>
              <tbody>
                {catalogs.map((c, i) => (
                  <tr key={c.id}>
                    <th scope='row' className={`${td} text-left font-semibold`}>
                      <span
                        className='mr-2 inline-block size-2.5'
                        style={{ background: COLORS[i % COLORS.length] }}
                      />
                      {catalogName(c, c.id)}
                    </th>
                    <td className={`${td} text-right whitespace-nowrap tabular-nums`}>
                      {size(c.used)}
                    </td>
                    <td className={`${td} text-right whitespace-nowrap`}>
                      {c.published && !c.followed ? t("storage.ownFiles") : size(c.quota)}
                    </td>
                    <td className={`${td} text-right`}>
                      <Link to={catalogPath(c.id)} className={buttonClassName()}>
                        {c.followed ? t("storage.change") : t("storage.open")}
                      </Link>
                    </td>
                  </tr>
                ))}
              </tbody>
            </Table>
          </>
        )}
      </Panel>
      <Sharing />
    </Page>
  )
}

function Sharing() {
  const { t } = useTranslation()
  const options = useOptions()
  const set = useSetOptions()
  const value = (name: string) => optionValue(options.data, name)
  const cache = value("sharing.cache")
  return (
    <Panel>
      <PanelTitle>{t("storage.sharing.title")}</PanelTitle>
      {options.isPending ? (
        <Loading text={t("common.loadingSettings")} />
      ) : (
        <>
          <Toggle
            label={t("catalog.part.share")}
            note={t("storage.sharing.readsNote", {
              cache: size(typeof cache === "number" ? cache : 0),
            })}
            on={value("sharing.reads") === true}
            busy={isChanging(set, "sharing.reads")}
            change={(on) =>
              set.mutate({
                options: { "sharing.reads": on },
                done: on ? t("common.sharing.readsOn") : t("common.sharing.readsOff"),
              })
            }
          />
          <Toggle
            label={t("storage.sharing.healing")}
            note={t("storage.sharing.healingNote")}
            on={value("healing.enabled") === true}
            busy={isChanging(set, "healing.enabled")}
            change={(on) =>
              set.mutate({
                options: { "healing.enabled": on },
                done: on ? t("storage.sharing.healingOn") : t("storage.sharing.healingOff"),
              })
            }
          />
          <Toggle
            label={t("storage.sharing.bittorrent")}
            note={t("storage.sharing.bittorrentNote")}
            on={value("bittorrent.seed") === true && value("sources.bittorrent.enabled") === true}
            busy={isChanging(set, "bittorrent.seed")}
            change={(on) =>
              set.mutate({
                options: { "bittorrent.seed": on, "sources.bittorrent.enabled": on },
                done: on ? t("storage.sharing.bittorrentOn") : t("storage.sharing.bittorrentOff"),
              })
            }
          />
        </>
      )}
      {set.error && <Problem>{set.error.message}</Problem>}
    </Panel>
  )
}
