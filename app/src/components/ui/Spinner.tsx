import { twMerge } from "tailwind-merge"

/** A turning square-cornered arc that shows work in progress. */
export function Spinner({ size = 14, className }: { size?: number; className?: string }) {
  return (
    <svg
      aria-hidden='true'
      width={size}
      height={size}
      viewBox='0 0 24 24'
      fill='none'
      stroke='currentColor'
      strokeWidth={2.5}
      className={twMerge("shrink-0 animate-spin motion-reduce:animate-none", className)}
    >
      <path d='M12 3a9 9 0 1 1-9 9' strokeLinecap='square' />
    </svg>
  )
}

/** Stands in for a part of a page while its data loads. */
export function Loading({ text, className }: { text: string; className?: string }) {
  return (
    <p
      role='status'
      className={twMerge("flex min-h-control items-center gap-2 text-muted", className)}
    >
      <Spinner />
      {text}
    </p>
  )
}

/** A grey bar that holds the place of text while it loads. */
export function Placeholder({ className }: { className?: string }) {
  return (
    <span
      aria-hidden='true'
      className={twMerge(
        "inline-block h-[1em] w-24 animate-pulse bg-empty align-middle motion-reduce:animate-none",
        className,
      )}
    />
  )
}
