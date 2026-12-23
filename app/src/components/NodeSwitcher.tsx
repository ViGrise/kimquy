import { twMerge } from "tailwind-merge"
import { useEffect, useRef, useState } from "react"
import { useTranslation } from "react-i18next"
import { ActionButton, Field, Icon, Modal, Note } from "@/components/ui"
import { useAddNode, useRemoteNodes, useRemoveNode } from "@/services/nodes/nodes.hook"
import {
  chooseNode,
  chosenNode,
  inDesktopApp,
  sentInTheClear,
} from "@/services/nodes/nodes.service"
import { optionValue, useOptions } from "@/services/options/options.hook"

const ITEM =
  "flex w-full min-h-control items-center gap-2 px-3 text-start text-sm text-[#d7e4d9] hover:bg-forest-850"

/**
 * Which node the desktop app shows, and a menu to switch to another one or
 * add one: a node on another machine that serves the web interface.
 */
export function NodeSwitcher() {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)
  const [adding, setAdding] = useState(false)
  const nodes = useRemoteNodes()
  const remove = useRemoveNode()
  const own = optionValue(useOptions().data, "network.name")
  const menu = useRef<HTMLDivElement>(null)
  const chosen = chosenNode()
  const current = nodes.data?.find((n) => n.url === chosen)
  const thisNode = inDesktopApp() ? t("layout.nodes.thisComputer") : t("layout.nodes.thisNode")

  useEffect(() => {
    if (!open) return
    const outside = (event: MouseEvent) => {
      if (!menu.current?.contains(event.target as Node)) setOpen(false)
    }
    const pressed = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false)
    }
    document.addEventListener("mousedown", outside)
    document.addEventListener("keydown", pressed)
    return () => {
      document.removeEventListener("mousedown", outside)
      document.removeEventListener("keydown", pressed)
    }
  }, [open])

  return (
    <div ref={menu} className='relative px-3 max-md:hidden'>
      <button
        type='button'
        aria-haspopup='menu'
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className='flex w-full min-h-control items-center justify-between gap-2 border border-forest-700 px-2.5 text-start text-sm text-[#e3eee5] hover:bg-forest-850'
      >
        <span className='min-w-0 truncate'>
          <span className='block text-xs text-[#9eb8a5]'>{t("layout.nodes.label")}</span>
          {chosen ? (current?.name ?? chosen) : typeof own === "string" ? own : thisNode}
        </span>
        <Icon name='chevron' size={14} />
      </button>
      {open && (
        <div
          role='menu'
          className='absolute inset-x-3 top-full z-30 mt-1 border border-forest-700 bg-forest-950 shadow-lg'
        >
          <button
            type='button'
            role='menuitemradio'
            aria-checked={!chosen}
            onClick={() => chooseNode(null)}
            className={ITEM}
          >
            <span className='w-3.5'>{!chosen && <Icon name='tick' size={14} />}</span>
            {thisNode}
          </button>
          {nodes.data?.map((node) => (
            <div key={node.url} className='group flex items-center'>
              <button
                type='button'
                role='menuitemradio'
                aria-checked={chosen === node.url}
                onClick={() => chooseNode(node.url)}
                title={node.url}
                className={twMerge(ITEM, "min-w-0")}
              >
                <span className='w-3.5 shrink-0'>
                  {chosen === node.url && <Icon name='tick' size={14} />}
                </span>
                <span className='truncate'>{node.name}</span>
              </button>
              <button
                type='button'
                aria-label={t("layout.nodes.remove", { name: node.name })}
                onClick={() => remove.mutate(node.url)}
                className='grid size-control shrink-0 place-items-center text-[#9eb8a5] hover:bg-forest-850 hover:text-white'
              >
                <Icon name='close' size={12} />
              </button>
            </div>
          ))}
          <div className='border-t border-forest-700' />
          <button
            type='button'
            role='menuitem'
            onClick={() => {
              setOpen(false)
              setAdding(true)
            }}
            className={ITEM}
          >
            <span className='w-3.5' />
            {t("layout.nodes.add")}
          </button>
        </div>
      )}
      {nodes.error && <p className='mt-1 text-xs text-[#e8a49f]'>{nodes.error.message}</p>}
      {adding && <AddNodeDialog close={() => setAdding(false)} />}
    </div>
  )
}

function AddNodeDialog({ close }: { close: () => void }) {
  const { t } = useTranslation()
  const add = useAddNode()
  const [name, setName] = useState("")
  const [address, setAddress] = useState("")
  return (
    <Modal title={t("layout.nodes.addTitle")} close={close}>
      <form className='flex flex-col gap-3' onSubmit={(event) => event.preventDefault()}>
        <p className='text-sm text-muted'>{t("layout.nodes.addNote")}</p>
        <Field
          label={t("layout.nodes.address")}
          required
          placeholder={t("layout.nodes.addressPlaceholder")}
          value={address}
          onChange={(e) => setAddress(e.target.value)}
        />
        <Field
          label={t("layout.nodes.name")}
          placeholder={t("layout.nodes.namePlaceholder")}
          value={name}
          onChange={(e) => setName(e.target.value)}
          note={t("layout.nodes.nameNote")}
        />
        {sentInTheClear(address) && (
          <Note tone='warn' title={t("layout.nodes.clearTitle")}>
            <span className='text-sm'>{t("layout.nodes.clearText")}</span>
          </Note>
        )}
        {add.error && <Note tone='bad' title={add.error.message} />}
        <div className='flex gap-1.5'>
          <ActionButton
            look='main'
            disabled={!address.trim()}
            action={() => add.mutateAsync({ name, address }).catch(() => {})}
          >
            {t("layout.nodes.addSubmit")}
          </ActionButton>
          <ActionButton action={async () => close()}>{t("common.cancel")}</ActionButton>
        </div>
      </form>
    </Modal>
  )
}
