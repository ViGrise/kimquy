import { twMerge } from "tailwind-merge"
import { type ReactNode, useId } from "react"
import { useTranslation } from "react-i18next"
import { Icon, Pill } from "@/components/ui"
import { useDrafts } from "@/hooks/useDrafts"
import type { Option } from "@/services/options/options.type"
import { useLayoutStore } from "@/stores/useLayoutStore"
import { isChanged } from "@/utils/options"

/** The place of a section on the page, for addresses that name it. */
export const sectionId = (name: string) => `settings-${name}`

/** Options under a title that folds them, as the person left it. */
export function Section({
  name,
  title,
  options,
  opened = true,
  fixed = false,
  children,
}: {
  /** Tells the section from the others in what the browser keeps. */
  name: string
  title: string
  options: Option[]
  /** Whether it is open until the person folds or opens it. */
  opened?: boolean
  /** Whether it stays open, as in the results of a search. */
  fixed?: boolean
  children: ReactNode
}) {
  const { t } = useTranslation()
  const { settingsOpen, change } = useLayoutStore()
  const { drafts } = useDrafts()
  const id = useId()
  const open = fixed || (settingsOpen[name] ?? opened)
  const changed = options.filter(isChanged).length
  const unsaved = options.some((option) => option.name in drafts.options)
  return (
    <section id={sectionId(name)} className='mb-3 border border-line last:mb-0'>
      <h2 className={twMerge("bg-paper", open && "border-b border-line")}>
        <button
          type='button'
          disabled={fixed}
          aria-expanded={open}
          aria-controls={id}
          onClick={() => change({ settingsOpen: { ...settingsOpen, [name]: !open } })}
          className='flex min-h-11 w-full items-center gap-2.5 px-3 text-start enabled:hover:text-accent'
        >
          {!fixed && (
            <span className={twMerge("shrink-0 text-accent", !open && "-rotate-90 rtl:rotate-90")}>
              <Icon name='chevron' size={16} />
            </span>
          )}
          <span className='font-display text-lg font-bold'>{title}</span>
          <span className='ms-auto flex shrink-0 items-center gap-2'>
            {unsaved && <Pill tone='warn'>{t("settings.unsavedPill")}</Pill>}
            {changed > 0 && <Pill tone='good'>{t("settings.changedPill")}</Pill>}
            <Pill tone='neutral'>{options.length}</Pill>
          </span>
        </button>
      </h2>
      {open && (
        <div id={id} className='px-3'>
          {children}
        </div>
      )}
    </section>
  )
}
