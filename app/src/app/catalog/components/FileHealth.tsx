import { useTranslation } from "react-i18next"
import { FileLabel } from "@/components/FileLabel"
import { type Column, DataTable, Panel, PanelTitle } from "@/components/ui"
import { useStatus } from "@/services/node/node.hook"
import type { Catalog, FileHealth as Health, Spread } from "@/services/node/node.type"
import { number, size } from "@/utils/format"

/** From the best to the worst, with their colors. */
const KINDS: [kind: keyof Spread, color: string][] = [
  ["enough", "bg-forest-500"],
  ["below", "bg-warn"],
  ["critical", "bg-bad"],
  ["lost", "bg-bad-ink"],
  ["unknown", "bg-muted"],
]

/** How many files of a catalog have enough live pieces, and which have the fewest. */
export function FileHealth({ catalog }: { catalog: Catalog }) {
  const { t } = useTranslation()
  const status = useStatus(catalog.id).data
  if (!status || status.checked === 0) return null
  const { spread, checked, files, listed, belowTarget } = status
  const kinds = KINDS.filter(([kind]) => spread[kind].count > 0)
  const columns: Column<Health>[] = [
    {
      id: "file",
      name: t("explore.column.file"),
      value: (file) => file.path,
      cell: (file) => <FileLabel path={file.path}>{file.path}</FileLabel>,
      className: "w-[56%]",
    },
    {
      id: "live",
      name: t("catalog.health.live"),
      number: true,
      value: (file) => file.live,
      cell: (file) => file.live,
    },
    {
      id: "target",
      name: t("catalog.health.target"),
      number: true,
      value: (file) => file.target,
      cell: (file) => file.target,
    },
    {
      id: "needed",
      name: t("catalog.health.needed"),
      number: true,
      value: (file) => file.needed,
      cell: (file) => file.needed,
    },
  ]
  return (
    <Panel>
      <PanelTitle
        note={
          checked < files
            ? t("catalog.health.sample", { checked: number(checked), files: number(files) })
            : t("catalog.health.all", { count: files })
        }
      >
        {t("catalog.health.title")}
      </PanelTitle>
      <div aria-hidden='true' className='flex h-4 gap-px overflow-hidden bg-empty'>
        {kinds.map(([kind, color]) => (
          <span
            key={kind}
            className={`min-w-1 ${color}`}
            style={{ width: `${(spread[kind].count / checked) * 100}%` }}
          />
        ))}
      </div>
      <ul className='mt-2 flex flex-wrap gap-x-6 gap-y-1'>
        {kinds.map(([kind, color]) => (
          <li key={kind} className='flex items-baseline gap-2'>
            <span className={`size-2.5 shrink-0 ${color}`} />
            <span>{t(`catalog.health.is.${kind}`)}</span>
            <span className='text-sm text-muted tabular-nums'>
              {t("catalog.health.files", {
                count: spread[kind].count,
                size: size(spread[kind].bytes),
              })}
            </span>
          </li>
        ))}
      </ul>
      {listed.length > 0 && (
        <details className='mt-3 border-t border-line-soft pt-2'>
          <summary className='min-h-6 font-semibold text-accent'>
            {t("catalog.health.weakest", { count: belowTarget })}
          </summary>
          <div className='mt-1 max-h-90 overflow-y-auto'>
            <DataTable
              id='weak-files'
              label={t("catalog.health.title")}
              columns={columns}
              rows={listed}
              rowKey={(file) => file.content + file.path}
              minWidth={560}
            />
          </div>
          {belowTarget > listed.length && (
            <p className='mt-1 text-sm text-muted'>
              {t("catalog.health.more", { count: belowTarget - listed.length })}
            </p>
          )}
        </details>
      )}
    </Panel>
  )
}
