import { twMerge } from "tailwind-merge"
import { useId } from "react"
import { useTranslation } from "react-i18next"
import { PathPicker } from "@/components/PathPicker"
import { Button, INPUT_CLASS, Pill, Problem, SelectBox, Spinner, Switch } from "@/components/ui"
import { useDrafts } from "@/hooks/useDrafts"
import { useClient } from "@/providers/ClientProvider"
import { useOptionProblem, useSetOptions } from "@/services/options/options.hook"
import type { Option, OptionValue } from "@/services/options/options.type"
import { isChanged, readValue, written } from "@/utils/options"
import { HINTS } from "../settings.constant"

/** The default of an option, as the helper text names it. */
function useShownDefault(option: Option): string {
  const { t } = useTranslation()
  const { default: value, kind } = option
  if (value === null || (Array.isArray(value) && value.length === 0)) {
    return t("settings.default.none")
  }
  if (kind === "flag") return value ? t("settings.default.on") : t("settings.default.off")
  if ((kind === "count" || kind === "size") && value === 0) return t("settings.default.zero")
  if (kind === "seconds" && typeof value === "number") {
    return t("settings.default.seconds", { count: value })
  }
  return written(value, kind).replaceAll("\n", ", ")
}

export function OptionRow({ option }: { option: Option }) {
  const { t } = useTranslation()
  const { desktop } = useClient()
  const set = useSetOptions()
  const id = useId()
  const shownDefault = useShownDefault(option)
  const change = (value: OptionValue, saved?: () => void) =>
    set.mutate(
      {
        options: { [option.name]: value },
        done: t("settings.changed", { name: option.name }),
      },
      { onSuccess: saved },
    )
  return (
    <div className='grid grid-cols-[minmax(0,1fr)_minmax(0,1fr)] items-start gap-x-6 gap-y-2 border-b border-line-soft py-3 last:border-0 max-lg:grid-cols-1'>
      <div className='min-w-0'>
        <div className='flex flex-wrap items-center gap-2'>
          <label htmlFor={id} id={`${id}-label`} className='font-semibold break-all'>
            {option.name}
          </label>
          {isChanged(option) && <Pill tone='good'>{t("settings.changedPill")}</Pill>}
          {!option.live && <Pill tone='neutral'>{t("settings.restartPill")}</Pill>}
        </div>
        {option.about && <p className='mt-0.5 text-sm text-muted'>{option.about}</p>}
        <p className='mt-0.5 text-xs text-muted'>
          {t("settings.default.label", { value: shownDefault })}
        </p>
      </div>
      <div className='flex flex-col gap-1'>
        {option.onMachine && !desktop ? (
          <FixedOption id={id} option={option} />
        ) : (
          <OptionControl id={id} option={option} change={change} busy={set.isPending} />
        )}
        {set.error && <Problem>{set.error.message}</Problem>}
      </div>
    </div>
  )
}

/** The value of an option that only a person at the node's machine changes. */
function FixedOption({ id, option }: { id: string; option: Option }) {
  const { t } = useTranslation()
  return (
    <>
      {option.kind === "flag" ? (
        <div className='flex items-center gap-2'>
          <Switch
            id={id}
            labelledBy={`${id}-label`}
            on={option.value === true}
            change={() => {}}
            disabled
          />
          <span className='text-sm text-muted'>
            {option.value ? t("settings.on") : t("settings.off")}
          </span>
        </div>
      ) : (
        <output id={id} className='whitespace-pre-wrap wrap-anywhere'>
          {written(option.value, option.kind) || t("settings.notSet")}
        </output>
      )}
      <p className='m-0 text-xs text-muted'>{t("settings.onMachine")}</p>
    </>
  )
}

/** The control for an option, by its kind. */
function OptionControl({
  id,
  option,
  change,
  busy,
}: {
  id: string
  option: Option
  /** Calls `saved` once the node took the value. */
  change: (value: OptionValue, saved?: () => void) => void
  busy: boolean
}) {
  const { t } = useTranslation()
  const shown = written(option.value, option.kind)
  // What the person typed stays until the node took it, also when the node
  // refuses it.
  const { drafts, setOption } = useDrafts()
  const setText = (typed?: string) => setOption(option.name, typed === shown ? undefined : typed)
  const text = drafts.options[option.name] ?? shown
  const edited = text !== shown
  const problem = useOptionProblem(option.name, edited ? readValue(text, option.kind) : undefined)
  const reset = option.origin !== "default" && (
    <Button disabled={busy} onClick={() => change(null, () => setText(undefined))}>
      {t("settings.useDefault")}
    </Button>
  )

  if (option.kind === "flag") {
    return (
      <div className='flex flex-col gap-1'>
        <div className='flex items-center gap-2'>
          <Switch
            id={id}
            labelledBy={`${id}-label`}
            on={option.value === true}
            busy={busy}
            disabled={option.blocked !== null}
            change={(on) => change(on)}
          />
          <span className='text-sm text-muted'>
            {option.value ? t("settings.on") : t("settings.off")}
          </span>
          {reset}
        </div>
        {option.blocked && <p className='m-0 text-xs text-muted'>{option.blocked}</p>}
      </div>
    )
  }

  if (option.kind === "word") {
    return (
      <div className='flex items-center gap-2'>
        <SelectBox
          id={id}
          labelledBy={`${id}-label`}
          value={String(option.value ?? "")}
          options={option.choices.map((choice): [string, string] => [choice, choice])}
          disabled={busy}
          change={(choice) => change(choice)}
          className='min-w-0'
        />
        {busy && <Spinner className='text-muted' />}
        {reset}
      </div>
    )
  }

  const hint = HINTS[option.kind]
  const save = () => change(readValue(text, option.kind), () => setText(undefined))
  const checked = {
    "aria-invalid": problem !== undefined,
    "aria-describedby": problem ? `${id}-problem` : undefined,
  }
  return (
    <div className='flex flex-col gap-1'>
      <div className='flex items-start gap-2'>
        <div className='flex min-w-0 flex-1 items-center gap-2'>
          {option.kind === "list" ? (
            <textarea
              id={id}
              value={text}
              rows={Math.max(2, Math.min(6, text.split("\n").length + 1))}
              placeholder={t("settings.listPlaceholder")}
              spellCheck={false}
              {...checked}
              onChange={(e) => setText(e.target.value)}
              className={twMerge(INPUT_CLASS, "py-1.5 font-mono text-sm", problem && "border-bad")}
            />
          ) : (
            <input
              id={id}
              type='text'
              inputMode={
                option.kind === "count" || option.kind === "seconds" ? "numeric" : undefined
              }
              value={text}
              placeholder={hint?.placeholder ?? t("settings.notSet")}
              spellCheck={false}
              onChange={(e) => setText(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && edited && !problem) save()
              }}
              {...checked}
              className={twMerge(INPUT_CLASS, problem && "border-bad")}
            />
          )}
          {(option.kind === "file" || option.kind === "folder") && (
            <PathPicker kind={option.kind} value={text} change={setText} />
          )}
          {hint?.suffix && <span className='text-sm text-muted'>{t("settings.seconds")}</span>}
        </div>
        {edited ? (
          <Button look='main' loading={busy} disabled={!!problem} onClick={save}>
            {t("common.save")}
          </Button>
        ) : (
          reset
        )}
      </div>
      <p id={`${id}-problem`} aria-live='polite' className='text-sm text-bad-ink empty:hidden'>
        {problem}
      </p>
    </div>
  )
}
