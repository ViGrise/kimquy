import { type InputHTMLAttributes, useId } from "react"

export const INPUT_CLASS =
  "min-h-control w-full appearance-none border border-line-strong bg-surface px-2.5 text-base placeholder:text-muted"

export function Field({
  label,
  note,
  ...input
}: InputHTMLAttributes<HTMLInputElement> & { label: string; note?: string }) {
  const id = useId()
  return (
    <div className='flex min-w-0 flex-1 flex-col gap-1'>
      <label htmlFor={id} className='text-sm font-semibold'>
        {label}
      </label>
      <input id={id} autoComplete='off' spellCheck={false} {...input} className={INPUT_CLASS} />
      {note && <span className='text-sm text-muted'>{note}</span>}
    </div>
  )
}
