import type { FormEvent } from "react"
import { useTranslation } from "react-i18next"
import { Button, Field, Problem } from "@/components/ui"
import { useDrafts } from "@/hooks/useDrafts"
import {
  optionValue,
  useOptionProblem,
  useOptions,
  useSetOptions,
} from "@/services/options/options.hook"

const NAME = "network.name"

/** The name this node gives itself, which others see. */
export function OwnName() {
  const { t } = useTranslation()
  const options = useOptions()
  const set = useSetOptions()
  const kept = optionValue(options.data, NAME)
  const current = typeof kept === "string" ? kept : ""
  const { drafts, setOption } = useDrafts()
  const typed = drafts.options[NAME]
  const setTyped = (text?: string) => setOption(NAME, text === current ? undefined : text)
  const name = (typed ?? current).trim()
  const problem = useOptionProblem(NAME, name === current ? undefined : name || null)
  const submit = (event: FormEvent) => {
    event.preventDefault()
    set.mutate(
      {
        options: { [NAME]: name || null },
        done: name ? t("settings.name.done", { name }) : t("settings.name.removed"),
      },
      { onSuccess: () => setTyped(undefined) },
    )
  }
  return (
    <form onSubmit={submit} className='flex flex-col gap-2'>
      <div className='flex items-end gap-2'>
        <Field
          label={t("settings.name.label")}
          placeholder={t("settings.name.placeholder")}
          maxLength={64}
          value={typed ?? current}
          onChange={(event) => setTyped(event.target.value)}
        />
        <Button
          type='submit'
          loading={set.isPending}
          disabled={!options.data || name === current || !!problem}
          className='shrink-0'
        >
          {t("common.save")}
        </Button>
      </div>
      <p className='text-sm text-muted'>{t("settings.name.note")}</p>
      <p aria-live='polite' className='text-sm text-bad-ink empty:hidden'>
        {problem}
      </p>
      {set.error && <Problem>{set.error.message}</Problem>}
    </form>
  )
}
