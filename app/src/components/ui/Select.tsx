import { twMerge } from "tailwind-merge"
import { useId } from "react"
import { INPUT_CLASS } from "./Field"

export function Select({
  label,
  value,
  options,
  change,
}: {
  label: string
  value: string
  options: [value: string, text: string][]
  change: (value: string) => void
}) {
  const id = useId()
  return (
    <div className='flex min-w-0 flex-1 flex-col gap-1'>
      <label htmlFor={id} className='text-sm font-semibold'>
        {label}
      </label>
      <select
        id={id}
        value={value}
        onChange={(e) => change(e.target.value)}
        className={twMerge(INPUT_CLASS, "select")}
      >
        {options.map(([option, text]) => (
          <option key={option} value={option}>
            {text}
          </option>
        ))}
      </select>
    </div>
  )
}
