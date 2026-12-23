import { useId } from "react"
import { useTranslation } from "react-i18next"
import { Button, Loading, Note, Panel, Problem } from "@/components/ui"
import { useDebouncedValue } from "@/hooks/useDebouncedValue"
import { useDrafts } from "@/hooks/useDrafts"
import { CHECK_DELAY } from "@/services/options/options.constant"
import { useConfigCheck, useConfigText, useWriteConfig } from "@/services/options/options.hook"

/** The configuration file as text, checked as it is typed and saved only when the node accepts it. */
export function FileEditor() {
  const { t } = useTranslation()
  const file = useConfigText()
  const write = useWriteConfig()
  const { drafts, setFile } = useDrafts()
  const draft = drafts.file
  const id = useId()
  const loaded = file.data?.text
  const current = draft?.text ?? loaded ?? ""
  const edited = draft !== undefined && draft.text !== loaded
  const settled = useDebouncedValue(edited ? current : undefined, CHECK_DELAY)
  const check = useConfigCheck(settled)
  const checked = settled === current && check.data ? check.data : undefined

  if (file.isPending) {
    return (
      <Panel>
        <Loading text={t("settings.file.loading")} />
      </Panel>
    )
  }
  // Without the file an empty field would replace it whole when it is saved.
  if (!file.data) {
    return (
      <Panel>
        <Problem>{file.error?.message}</Problem>
      </Panel>
    )
  }
  return (
    <Panel>
      <div className='mb-2 flex flex-wrap items-baseline justify-between gap-2'>
        <label htmlFor={id} className='font-semibold'>
          {file.data.path}
        </label>
        <span className='text-sm text-muted'>{t("settings.file.note")}</span>
      </div>
      <textarea
        id={id}
        value={current}
        rows={24}
        spellCheck={false}
        autoCapitalize='off'
        autoCorrect='off'
        aria-invalid={checked?.ok === false}
        aria-describedby={`${id}-check`}
        onChange={(e) => {
          const text = e.target.value
          const base = draft?.base ?? file.data.text
          setFile(text === file.data.text ? undefined : { text, base })
        }}
        className='w-full resize-y border border-line-strong bg-surface px-3 py-2 font-mono text-sm leading-relaxed'
      />
      <div id={`${id}-check`} className='mt-2' aria-live='polite'>
        {!edited ? (
          <p className='text-sm text-muted'>{t("settings.file.unchanged")}</p>
        ) : !checked ? (
          <Loading text={t("settings.file.checking")} className='min-h-0 text-sm' />
        ) : checked.ok ? (
          <Note tone='good' title={t("settings.file.accepted")} />
        ) : (
          <Note tone='bad' title={t("settings.file.refused")}>
            <span className='font-mono text-sm whitespace-pre-wrap'>{checked.error}</span>
          </Note>
        )}
      </div>
      {edited && draft.base !== loaded && (
        <div className='mt-2'>
          <Note tone='warn' title={t("settings.file.changed")} />
        </div>
      )}
      <div className='mt-3 flex flex-wrap gap-1.5'>
        <Button
          look='main'
          loading={write.isPending}
          disabled={!edited || checked?.ok !== true}
          onClick={() =>
            write.mutate(
              { text: current, done: t("settings.file.saved") },
              { onSuccess: () => setFile(undefined) },
            )
          }
        >
          {t("common.save")}
        </Button>
        <Button disabled={!edited || write.isPending} onClick={() => setFile(undefined)}>
          {t("settings.file.discard")}
        </Button>
      </div>
      {write.error && <Problem>{write.error.message}</Problem>}
    </Panel>
  )
}
