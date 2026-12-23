import { twMerge } from "tailwind-merge"
import { type InputHTMLAttributes, type LabelHTMLAttributes, useId } from "react"

export const INPUT_CLASS =
  "min-h-control w-full appearance-none border border-line-strong bg-surface px-2.5 text-base placeholder:text-muted"

/** The name of a field, with a red star when the person must fill it. */
export const Label = ({
  required,
  children,
  ...label
}: LabelHTMLAttributes<HTMLLabelElement> & { required?: boolean }) => (
  <label {...label} className={twMerge("text-sm font-semibold", required && "required")}>
    {children}
  </label>
)

export function Field({
  label,
  note,
  required,
  ...input
}: InputHTMLAttributes<HTMLInputElement> & { label: string; note?: string }) {
  const id = useId()
  return (
    <div className='flex min-w-0 flex-1 flex-col gap-1'>
      <Label htmlFor={id} required={required}>
        {label}
      </Label>
      <input
        id={id}
        autoComplete='off'
        spellCheck={false}
        // An empty field is not called wrong before the person came to it.
        aria-required={required}
        {...input}
        className={INPUT_CLASS}
      />
      {note && <span className='text-sm text-muted'>{note}</span>}
    </div>
  )
}
