import { useTranslation } from "react-i18next"
import { Button, Spinner } from "@/components/ui"
import { NAMES_SHOWN } from "@/services/publishing/publishing.constant"
import type { Upload } from "@/services/uploads/uploads.type"
import { useUploadStore } from "@/stores/useUploadStore"
import { number, size } from "@/utils/format"

/** The files on their way from this computer to the node, below every page. */
export function UploadsPanel() {
  const { t } = useTranslation()
  const uploads = useUploadStore((state) => state.uploads)
  if (uploads.length === 0) return null
  return (
    <section
      aria-label={t("upload.title")}
      className='flex max-h-[40%] shrink-0 flex-col gap-3 overflow-y-auto border-t border-line bg-surface px-page py-2.5'
    >
      {uploads.map((upload) => (
        <Row key={upload.id} upload={upload} />
      ))}
    </section>
  )
}

function Row({ upload }: { upload: Upload }) {
  const { t } = useTranslation()
  const { retry, replace, close } = useUploadStore()
  const { id, label, files, bytes, done, there, elsewhere, kept, active, failed, ended } = upload
  const moving = Object.entries(active)
  const sent = upload.sent + moving.reduce((sum, [, there]) => sum + there, 0)
  // Files without a byte are on their way too.
  const share = bytes > 0 ? Math.min(1, sent / bytes) : ended ? 1 : done / files
  const state = ended
    ? failed.length === 0
      ? done > 0 && t(upload.toFolder ? "upload.inFolder" : "upload.published")
      : t("upload.someFailed")
    : upload.away
      ? t("upload.away")
      : upload.publishing && moving.length === 0
        ? t("upload.publishing")
        : `${size(sent)} / ${size(bytes)}`
  return (
    <article className='flex flex-col gap-1.5'>
      <div className='flex flex-wrap items-center gap-x-3 gap-y-1'>
        <strong className='min-w-0 truncate'>
          <bdi>{label}</bdi>
        </strong>
        <span className='text-sm text-muted tabular-nums'>
          {t("upload.progress", { done: number(done), total: number(files) })}
          {there > 0 && `, ${t("upload.there", { total: there })}`}
        </span>
        <span role='status' className='flex flex-1 items-center gap-1.5 text-sm'>
          {!ended && <Spinner size={12} />}
          {state}
        </span>
        {ended && failed.length > 0 && (
          <Button onClick={() => retry(id)}>{t("upload.retry")}</Button>
        )}
        <Button onClick={() => close(id)}>{t(ended ? "common.close" : "common.cancel")}</Button>
      </div>
      <div
        role='progressbar'
        aria-label={label}
        aria-valuenow={Math.round(share * 100)}
        className='h-1.5 bg-paper'
      >
        <div className='h-full bg-forest-500' style={{ width: `${share * 100}%` }} />
      </div>
      {moving.length > 0 && (
        <ul className='text-sm text-muted'>
          {moving.map(([path, there]) => (
            <li key={path} className='flex justify-between gap-3'>
              <bdi className='min-w-0 truncate'>{path}</bdi>
              <span className='shrink-0 tabular-nums'>{size(there)}</span>
            </li>
          ))}
        </ul>
      )}
      {elsewhere.length > 0 && (
        <ul className='max-h-32 overflow-y-auto text-sm text-muted'>
          {elsewhere.map(({ path, at }) => (
            <li key={path} className='wrap-anywhere'>
              {t("upload.elsewhere", { path, at })}
            </li>
          ))}
        </ul>
      )}
      {kept.length > 0 && (
        <div className='flex flex-wrap items-center gap-x-3 gap-y-1 text-sm text-warn-ink'>
          <span className='min-w-0 flex-1 wrap-anywhere'>
            {t("upload.kept", { total: kept.length })}{" "}
            <bdi>{kept.slice(0, NAMES_SHOWN).join(", ")}</bdi>
            {kept.length > NAMES_SHOWN &&
              t("publishing.folders.andMore", { count: kept.length - NAMES_SHOWN })}
          </span>
          {ended && !upload.toFolder && (
            <Button onClick={() => replace(id)}>{t("upload.replace")}</Button>
          )}
        </div>
      )}
      {failed.length > 0 && (
        <ul className='max-h-32 overflow-y-auto text-sm text-bad-ink'>
          {failed.map(({ path, error }) => (
            <li key={path} className='wrap-anywhere'>
              <bdi>{path}</bdi>: {error}
            </li>
          ))}
        </ul>
      )}
    </article>
  )
}
