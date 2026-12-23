import { type KeyboardEvent, useId, useRef, useState } from "react"
import { useTranslation } from "react-i18next"
import { INPUT_CLASS } from "./Field"
import { Icon } from "./Icon"
import { Options } from "./Select"

/** A text field with a list of values to pick from; others can be typed. */
export function ComboField({
  label,
  note,
  value,
  offers,
  change,
}: {
  label: string
  note?: string
  value: string
  offers: string[]
  change: (value: string) => void
}) {
  const { t } = useTranslation()
  const id = useId()
  const box = useRef<HTMLDivElement>(null)
  const input = useRef<HTMLInputElement>(null)
  const [open, setOpen] = useState(false)
  // Typing narrows the list, and opening it shows every offer.
  const [typed, setTyped] = useState(false)
  const [active, setActive] = useState(-1)
  const wanted = value.toLocaleLowerCase()
  const shown = typed
    ? offers.filter((offer) => offer.toLocaleLowerCase().startsWith(wanted))
    : offers
  const listed = open && shown.length > 0

  const show = () => {
    setTyped(false)
    setActive(offers.indexOf(value))
    setOpen(true)
  }
  const pick = (index: number) => {
    const offer = shown[index]
    setOpen(false)
    if (offer !== undefined) change(offer)
  }
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      if (!listed) show()
      else if (event.key === "ArrowDown") setActive(Math.min(shown.length - 1, active + 1))
      else setActive(Math.max(0, active - 1))
    } else if (event.key === "Enter" && listed && active >= 0) {
      pick(active)
    } else if (event.key === "Escape" && listed) {
      // The dialog around it stays open.
      event.stopPropagation()
      setOpen(false)
    } else return
    event.preventDefault()
  }

  return (
    <div className='flex min-w-0 flex-1 flex-col gap-1'>
      <label id={`${id}-label`} htmlFor={id} className='text-sm font-semibold'>
        {label}
      </label>
      <div ref={box} className='relative'>
        <input
          ref={input}
          id={id}
          role='combobox'
          aria-autocomplete='list'
          aria-expanded={listed}
          aria-controls={`${id}-list`}
          aria-activedescendant={listed && active >= 0 ? `${id}-${active}` : undefined}
          autoComplete='off'
          spellCheck={false}
          value={value}
          onChange={(event) => {
            change(event.target.value)
            setTyped(true)
            setActive(-1)
            setOpen(true)
          }}
          onClick={() => !open && show()}
          onKeyDown={onKeyDown}
          onBlur={() => setOpen(false)}
          className={offers.length > 0 ? `${INPUT_CLASS} pe-9` : INPUT_CLASS}
        />
        {offers.length > 0 && (
          <button
            type='button'
            tabIndex={-1}
            aria-label={t("common.showList")}
            // The field keeps the focus, so the keys go on working.
            onPointerDown={(event) => event.preventDefault()}
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => {
              input.current?.focus()
              if (listed) setOpen(false)
              else show()
            }}
            className='absolute inset-y-0 end-0 grid w-9 place-items-center text-muted'
          >
            <span className={listed ? "rotate-180" : undefined}>
              <Icon name='chevron' size={14} />
            </span>
          </button>
        )}
      </div>
      {note && <span className='text-sm text-muted'>{note}</span>}
      {listed && (
        <Options
          id={`${id}-list`}
          own={id}
          labelledBy={`${id}-label`}
          box={box.current}
          options={shown.map((offer) => [offer, offer])}
          chosen={shown.indexOf(value)}
          active={active}
          setActive={setActive}
          pick={pick}
          close={() => setOpen(false)}
        />
      )}
    </div>
  )
}
