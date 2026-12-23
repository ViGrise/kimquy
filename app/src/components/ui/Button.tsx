import { twMerge } from "tailwind-merge"
import { type ButtonHTMLAttributes, type ReactNode, useState } from "react"
import { Spinner } from "./Spinner"

export type Look = "main" | "plain" | "danger"

const LOOKS: Record<Look, string> = {
  main: "bg-action text-white hover:bg-action-hover",
  plain: "border border-line-strong bg-surface text-accent-strong hover:bg-tint",
  danger: "border border-bad bg-surface text-bad-ink hover:bg-bad-soft",
}

export const buttonClassName = (look: Look = "plain", className?: string) =>
  twMerge(
    "inline-flex min-h-control items-center justify-center gap-1.5 px-3 text-sm font-semibold whitespace-nowrap disabled:opacity-55",
    LOOKS[look],
    className,
  )

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  look?: Look
  /** Shows a spinner and takes no click while what it started runs. */
  loading?: boolean
}

export function Button({ look, loading, disabled, className, children, ...rest }: ButtonProps) {
  return (
    <button
      type='button'
      {...rest}
      disabled={disabled || loading}
      aria-busy={loading || undefined}
      className={buttonClassName(look, className)}
    >
      {loading && <Spinner />}
      {children}
    </button>
  )
}

export function Problem({ children }: { children: ReactNode }) {
  return (
    <p role='alert' className='m-0 max-w-prose text-sm text-bad-ink'>
      {children}
    </p>
  )
}

/** A button that waits for what it started, and tells what went wrong. */
export function ActionButton({
  action,
  children,
  look,
  disabled,
}: {
  action: () => Promise<unknown>
  children: ReactNode
  look?: Look
  disabled?: boolean
}) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string>()
  return (
    <span className='inline-flex flex-col gap-1'>
      <Button
        look={look}
        disabled={disabled}
        loading={busy}
        onClick={async () => {
          setBusy(true)
          setError(undefined)
          try {
            await action()
          } catch (e) {
            setError((e as Error).message)
          } finally {
            setBusy(false)
          }
        }}
      >
        {children}
      </Button>
      {error && <Problem>{error}</Problem>}
    </span>
  )
}
