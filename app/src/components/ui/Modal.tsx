import { twMerge } from "tailwind-merge"
import { type ReactNode, useEffect, useId, useRef } from "react"
import { useTranslation } from "react-i18next"
import { Icon } from "./Icon"

export function Modal({
  title,
  close,
  large,
  children,
}: {
  title: string
  close: () => void
  /** Takes most of the window, for something to look at. */
  large?: boolean
  children: ReactNode
}) {
  const { t } = useTranslation()
  const dialog = useRef<HTMLDialogElement>(null)
  const id = useId()
  useEffect(() => {
    const shown = dialog.current
    shown?.showModal?.()
    // showModal focuses the first control, the close button; start at the
    // first field instead, or at the dialog itself when it has none.
    const field = shown?.querySelector<HTMLElement>(
      'input:not([type="hidden"], [type="file"], [disabled], [readonly]), [role="combobox"]:not([disabled]), textarea:not([disabled])',
    )
    ;(field ?? shown)?.focus()
    return () => shown?.close?.()
  }, [])
  return (
    <dialog
      ref={dialog}
      tabIndex={-1}
      aria-labelledby={id}
      onCancel={(e) => {
        // A file field in the dialog tells in the same way that no file was chosen.
        if (e.target !== e.currentTarget) return
        e.preventDefault()
        close()
      }}
      className={twMerge(
        "m-auto w-[min(500px,calc(100vw-32px))] bg-surface p-4 text-ink backdrop:bg-forest-950/45 backdrop:backdrop-blur-[3px]",
        large && "w-[min(1100px,calc(100vw-32px))]",
      )}
    >
      <div className='mb-3 flex items-center justify-between gap-4'>
        <h2 id={id} className='min-w-0 font-display text-xl font-bold tracking-tight wrap-anywhere'>
          {title}
        </h2>
        <button
          type='button'
          aria-label={t("common.close")}
          onClick={close}
          className='-my-1 -me-1.5 grid size-control place-items-center text-muted hover:bg-paper'
        >
          <Icon name='close' size={16} />
        </button>
      </div>
      {children}
    </dialog>
  )
}
