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
            "min-h-control shrink-0 border px-3 text-sm font-semibold whitespace-nowrap not-first-of-type:-ml-px",
            value === option
              ? "relative border-forest-800 bg-mint-100 text-forest-800"
              : "border-line-strong bg-white text-muted hover:bg-mint-100",
          )}
        >
          {text}
        </button>
      ))}
    </fieldset>
  )
}
