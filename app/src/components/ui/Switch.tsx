import { twMerge } from "tailwind-merge"
import { useId } from "react"
import { Spinner } from "./Spinner"

export interface SwitchProps {
  id?: string
  /** The id of the element that names the switch. */
  labelledBy: string
  on: boolean
  change: (on: boolean) => void
  /** The change runs: the switch shows where it goes, and takes no click until it is done. */
  busy?: boolean
  disabled?: boolean
}

/** An on and off switch. */
export function Switch({ id, labelledBy, on, change, busy, disabled }: SwitchProps) {
  return (
    <span className='inline-flex items-center gap-1.5'>
      <button
        id={id}
        type='button'
        role='switch'
        aria-checked={on}
        aria-labelledby={labelledBy}
        aria-busy={busy || undefined}
        disabled={disabled || busy}
        onClick={() => change(!on)}
        className={twMerge(
          "grid h-control w-9 shrink-0 place-items-center",
          disabled && "cursor-not-allowed opacity-40",
        )}
      >
        <span className={twMerge("relative h-[18px] w-8", on ? "bg-forest-500" : "bg-switch-off")}>
          <span
            className={twMerge(
              "absolute top-0.5 start-0.5 size-3.5 bg-white transition-transform duration-150 motion-reduce:transition-none",
              on ? "translate-x-3.5 rtl:-translate-x-3.5" : "translate-x-0",
            )}
          />
        </span>
      </button>
      {busy && <Spinner size={12} className='text-muted' />}
    </span>
  )
}

/** A switch on a row with its name and a note. */
export function Toggle({
  label,
  note,
  on,
  change,
  busy,
  disabled,
}: {
  label: string
  note?: string
  on: boolean
  change: (on: boolean) => void
  busy?: boolean
  disabled?: boolean
}) {
  const id = useId()
  return (
    <div className='flex items-center justify-between gap-4 border-b border-line-soft py-1.5 last:border-0'>
      <div>
        <strong id={id} className='block font-semibold'>
          {label}
        </strong>
        {note && <span className='text-sm text-muted'>{note}</span>}
      </div>
      <Switch labelledBy={id} on={on} change={change} busy={busy} disabled={disabled} />
    </div>
  )
}
