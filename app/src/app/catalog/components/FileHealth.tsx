import { useTranslation } from "react-i18next"
import { FileLabel } from "@/components/FileLabel"
import { SpreadBar } from "@/components/SpreadBar"
import { type Column, DataTable, Loading, Panel, PanelTitle, Problem } from "@/components/ui"
import { useStatus } from "@/services/node/node.hook"
import type { Catalog, FileHealth as Health } from "@/services/node/node.type"
import { number } from "@/utils/format"

/** How many files of a catalog have enough live pieces, and which have the fewest. */
export function FileHealth({ catalog }: { catalog: Catalog }) {
  const { t } = useTranslation()
  const { data: status, error } = useStatus(catalog.id)
  if (catalog.kind !== "content" || catalog.entries === 0 || status?.checked === 0) return null
  if (!status) {
    return (
      <Panel>
        <PanelTitle>{t("catalog.health.title")}</PanelTitle>
        {error ? <Problem>{error.message}</Problem> : <Loading text={t("catalog.pieces.asking")} />}
      </Panel>
    )
  }
  const { spread, checked, files, listed, belowTarget } = status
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
      <SpreadBar spread={spread} checked={checked} />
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
