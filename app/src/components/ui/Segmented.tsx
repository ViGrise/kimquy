import { twMerge } from "tailwind-merge"

/** A choice of a few values, as buttons side by side. */
export function Segmented<T extends string>({
  label,
  value,
  options,
  change,
}: {
  label: string
  value: T
  options: [value: T, text: string][]
  change: (value: T) => void
}) {
  return (
    <fieldset className='flex max-w-full min-w-0 overflow-x-auto'>
      <legend className='sr-only'>{label}</legend>
      {options.map(([option, text]) => (
        <button
          key={option}
          type='button'
          aria-pressed={value === option}
          onClick={() => change(option)}
          className={twMerge(
            "min-h-control shrink-0 border px-3 text-sm font-semibold whitespace-nowrap not-first-of-type:-ms-px",
            value === option
              ? "relative border-accent-strong bg-tint text-accent-strong"
              : "border-line-strong bg-surface text-muted hover:bg-tint",
          )}
        >
          {text}
        </button>
      ))}
    </fieldset>
  )
}
