import { useTranslation } from "react-i18next"
import { FileLabel } from "@/components/FileLabel"
import {
  ActionButton,
  Button,
  Loading,
  Panel,
  PanelTitle,
  Problem,
  Table,
  td,
  th,
} from "@/components/ui"
import { useApprove, useReview } from "@/services/catalogs/catalogs.hook"
import type { Catalog } from "@/services/node/node.type"
import { license, size } from "@/utils/format"

/** The files a locked catalog added, which wait for approval. */
export function Waiting({ catalog }: { catalog: Catalog }) {
  const { t } = useTranslation()
  const review = useReview(catalog.id, catalog.waiting)
  const approve = useApprove(catalog.id)
  if (catalog.waiting === 0) return null
  const waiting = review.data
  return (
    <Panel>
      <PanelTitle note={t("catalog.waiting.note")}>
        {t("catalog.waiting.title", { count: catalog.waiting })}
      </PanelTitle>
      {review.error && <Problem>{review.error.message}</Problem>}
      {review.isPending && <Loading text={t("catalog.files.loading")} />}
      {waiting && (
        <>
          <Table minWidth={640}>
            <thead>
              <tr>
                <th scope='col' className={`${th} w-[50%]`}>
                  {t("explore.column.file")}
                </th>
                <th scope='col' className={th}>
                  {t("explore.column.license")}
                </th>
                <th scope='col' className={`${th} text-right`}>
                  {t("explore.column.size")}
                </th>
                <th scope='col' className={th}>
                  <span className='sr-only'>{t("catalog.waiting.approve")}</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {waiting.files.map((file) => (
                <tr key={file.content}>
                  <th scope='row' className={`${td} text-left font-semibold wrap-anywhere`}>
                    <FileLabel path={file.path}>
                      {file.path}
                      {file.replaces && (
                        <span className='block text-sm font-normal text-muted'>
                          {t("catalog.waiting.replaces", { path: file.replaces })}
                        </span>
                      )}
                    </FileLabel>
                  </th>
                  <td className={td}>{license(file.license)}</td>
                  <td className={`${td} text-right whitespace-nowrap tabular-nums`}>
                    {size(file.size)}
                  </td>
                  <td className={`${td} text-right`}>
                    <ActionButton
                      action={() =>
                        approve.mutateAsync({
                          version: waiting.version,
                          files: [file.content],
                          done: t("catalog.waiting.done", { count: 1 }),
                        })
                      }
                    >
                      {t("catalog.waiting.approve")}
                    </ActionButton>
                  </td>
                </tr>
              ))}
            </tbody>
          </Table>
          <div className='mt-3 flex flex-wrap items-center gap-3'>
            <Button
              look='main'
              loading={approve.isPending}
              onClick={() =>
                approve.mutate({
                  version: waiting.version,
                  done: t("catalog.waiting.done", { count: waiting.total }),
                })
              }
            >
              {t("catalog.waiting.approveAll", { count: waiting.total })}
            </Button>
            {waiting.total > waiting.files.length && (
              <span className='text-sm text-muted'>
                {t("catalog.waiting.more", { count: waiting.total - waiting.files.length })}
              </span>
            )}
          </div>
          {approve.error && <Problem>{approve.error.message}</Problem>}
        </>
      )}
    </Panel>
  )
}
