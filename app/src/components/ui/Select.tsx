import { twMerge } from "tailwind-merge"
import { type KeyboardEvent, useEffect, useId, useLayoutEffect, useRef, useState } from "react"
import { isRtl } from "@/utils/direction"
import { INPUT_CLASS } from "./Field"
import { Icon, type IconName } from "./Icon"

export type SelectOption = [value: string, text: string]

/** How long letters typed one after another count as one word, in milliseconds. */
const WORD = 700
const MARGIN = 8
const MOST_HEIGHT = 320

/** A choice of one value from a list that opens below it. */
export function SelectBox({
  id,
  labelledBy,
  value,
  options,
  change,
  disabled,
  className,
  icon,
  compact,
}: {
  id?: string
  /** The id of the element that names the choice. */
  labelledBy: string
  value: string
  options: SelectOption[]
  change: (value: string) => void
  disabled?: boolean
  className?: string
  /** Shown before the text of the choice. */
  icon?: IconName
  /** Shows the icon alone on a phone. */
  compact?: boolean
}) {
  const own = useId()
  const box = useRef<HTMLButtonElement>(null)
  const [open, setOpen] = useState(false)
  const [active, setActive] = useState(0)
  const typed = useRef({ word: "", at: 0 })
  const listId = `${own}-list`
  const chosen = options.findIndex(([one]) => one === value)

  const show = () => {
    setActive(Math.max(0, chosen))
    setOpen(true)
  }
  const pick = (index: number) => {
    const option = options[index]
    setOpen(false)
    if (option && option[0] !== value) change(option[0])
  }

  /** The option that begins with the letters typed; one letter again goes to the next. */
  const find = (letter: string) => {
    const now = Date.now()
    const { word, at } = typed.current
    const next = now - at < WORD ? word + letter : letter
    typed.current = { word: next, at: now }
    const same = [...next].every((one) => one === next[0])
    const wanted = (same ? (next[0] ?? "") : next).toLocaleLowerCase()
    const from = open ? active : chosen
    const order = options.map((_, i) => (from + (same ? 1 : 0) + i) % options.length)
    return order.find((i) => options[i]?.[1].toLocaleLowerCase().startsWith(wanted))
  }

  const onKeyDown = (event: KeyboardEvent) => {
    const last = options.length - 1
    if (event.key === "Tab") {
      if (open) pick(active)
      return
    }
    const moves: Record<string, number> = {
      ArrowDown: Math.min(last, active + 1),
      ArrowUp: Math.max(0, active - 1),
      Home: 0,
      End: last,
      PageDown: Math.min(last, active + 10),
      PageUp: Math.max(0, active - 10),
    }
    const move = moves[event.key]
    if (event.key === "Escape") {
      if (!open) return
      // The dialog around it stays open.
      event.stopPropagation()
      setOpen(false)
    } else if (event.key === "Enter" || event.key === " ") {
      if (open) pick(active)
      else show()
    } else if (move !== undefined) {
      if (open) setActive(move)
      else show()
    } else if (event.key.length === 1 && !event.ctrlKey && !event.metaKey && !event.altKey) {
      const found = find(event.key)
      if (found === undefined) return
      setActive(found)
      setOpen(true)
    } else return
    event.preventDefault()
  }

  return (
    <>
      <button
        ref={box}
        id={id}
        type='button'
        role='combobox'
        aria-haspopup='listbox'
        aria-expanded={open}
        aria-controls={listId}
        aria-labelledby={`${labelledBy} ${own}-value`}
        aria-activedescendant={open ? `${own}-${active}` : undefined}
        disabled={disabled}
        onClick={() => (open ? setOpen(false) : show())}
        onKeyDown={onKeyDown}
        onBlur={() => setOpen(false)}
        className={twMerge(
          INPUT_CLASS,
          "flex items-center justify-between gap-2 text-start hover:border-accent disabled:opacity-55",
          open && "border-forest-500",
          className,
        )}
      >
        <span className='relative flex min-w-0 items-center gap-2'>
          {icon && <Icon name={icon} />}
          <span
            id={`${own}-value`}
            className={twMerge("min-w-0 truncate", compact && "max-md:sr-only")}
          >
            {options[chosen]?.[1] ?? value}
          </span>
        </span>
        <span className={twMerge("shrink-0 text-muted", open && "rotate-180")}>
          <Icon name='chevron' size={14} />
        </span>
      </button>
      {open && (
        <Options
          id={listId}
          own={own}
          labelledBy={labelledBy}
          box={box.current}
          options={options}
          chosen={chosen}
          active={active}
          setActive={setActive}
          pick={pick}
          close={() => setOpen(false)}
        />
      )}
    </>
  )
}

/** The list of a choice, open beside `box`. */
export function Options({
  id,
  own,
  labelledBy,
  box,
  options,
  chosen,
  active,
  setActive,
  pick,
  close,
}: {
  id: string
  own: string
  labelledBy: string
  box: HTMLElement | null
  options: SelectOption[]
  chosen: number
  active: number
  setActive: (index: number) => void
  pick: (index: number) => void
  close: () => void
}) {
  const list = useRef<HTMLUListElement>(null)

  // The top layer keeps the list above a dialog and unclipped by a panel.
  useLayoutEffect(() => {
    const shown = list.current
    if (!shown || !box) return
    shown.showPopover?.()
    const around = box.getBoundingClientRect()
    const below = window.innerHeight - around.bottom - MARGIN
    const above = around.top - MARGIN
    const wanted = Math.min(MOST_HEIGHT, shown.scrollHeight + 2)
    const up = below < wanted && above > below
    shown.style.maxHeight = `${Math.min(MOST_HEIGHT, up ? above : below)}px`
    shown.style.minWidth = `${around.width}px`
    const start = isRtl() ? around.right - shown.offsetWidth : around.left
    shown.style.left = `${Math.max(MARGIN, Math.min(start, window.innerWidth - shown.offsetWidth - MARGIN))}px`
    if (up) shown.style.bottom = `${window.innerHeight - around.top + 2}px`
    else shown.style.top = `${around.bottom + 2}px`
  }, [box])

  useEffect(() => {
    list.current?.children[active]?.scrollIntoView?.({ block: "nearest" })
  }, [active])

  // The list stands still on the screen, so it goes when what is behind it moves.
  useEffect(() => {
    const scrolled = (event: Event) => {
      if (!list.current?.contains(event.target as Node)) close()
    }
    window.addEventListener("scroll", scrolled, true)
    window.addEventListener("resize", close)
    return () => {
      window.removeEventListener("scroll", scrolled, true)
      window.removeEventListener("resize", close)
    }
  }, [close])

  return (
    <ul
      ref={list}
      id={id}
      role='listbox'
      aria-labelledby={labelledBy}
      popover='manual'
      className='fixed inset-auto z-50 m-0 max-w-[calc(100vw-16px)] overflow-y-auto border border-line-strong bg-surface p-0 text-base text-ink shadow-lg'
    >
      {options.map(([value, text], i) => (
        <li
          key={value}
          id={`${own}-${i}`}
          role='option'
          aria-selected={i === chosen}
          // The box keeps the focus, so the keys go on working.
          onPointerDown={(event) => event.preventDefault()}
          onMouseDown={(event) => event.preventDefault()}
          onPointerMove={() => i !== active && setActive(i)}
          onClick={() => pick(i)}
          className={twMerge(
            "flex min-h-control cursor-pointer items-center gap-2 px-2.5",
            i === active && "bg-tint",
            i === chosen && "font-semibold",
          )}
        >
          <span className='w-3.5 shrink-0 text-accent'>
            {i === chosen && <Icon name='tick' size={14} />}
          </span>
          {text}
        </li>
      ))}
    </ul>
  )
}

/** A choice with its label. */
export function Select({
  label,
  icon,
  value,
  options,
  change,
}: {
  label: string
  icon?: IconName
  value: string
  options: SelectOption[]
  change: (value: string) => void
}) {
  const id = useId()
  return (
    <div className='flex min-w-0 flex-1 flex-col gap-1'>
      <label id={`${id}-label`} htmlFor={id} className='text-sm font-semibold'>
        {label}
      </label>
      <SelectBox
        id={id}
        icon={icon}
        labelledBy={`${id}-label`}
        value={value}
        options={options}
        change={change}
      />
    </div>
  )
}
