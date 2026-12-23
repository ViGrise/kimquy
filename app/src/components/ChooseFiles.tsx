import { twMerge } from "tailwind-merge"
import { useRef, useState } from "react"
import { useTranslation } from "react-i18next"
import { FileLabel } from "@/components/FileLabel"
import { Button } from "@/components/ui"
import { useClient } from "@/providers/ClientProvider"
import type { Chosen } from "@/services/uploads/uploads.type"
import { chosenFrom, droppedFrom, withMore } from "@/utils/chosen"
import { size } from "@/utils/format"

/** How many of the chosen files are named. */
const SHOWN = 5

/** Files and folders of this computer, chosen or dropped. */
export function ChooseFiles({
  chosen,
  change,
}: {
  chosen: Chosen[]
  change: (chosen: Chosen[]) => void
}) {
  const { t } = useTranslation()
  const { keep, desktop } = useClient()
  const files = useRef<HTMLInputElement>(null)
  const folder = useRef<HTMLInputElement>(null)
  const [over, setOver] = useState(false)
  const bytes = chosen.reduce((sum, { file }) => sum + file.size, 0)
  const input = (label: string, ref: typeof files, isFolder: boolean) => (
    <input
      ref={ref}
      type='file'
      multiple
      aria-label={label}
      tabIndex={-1}
      className='sr-only'
      {...(isFolder && { webkitdirectory: "" })}
      onChange={(event) => {
        change(withMore(chosen, chosenFrom(event.target.files ?? [])))
        // The same files may be chosen again after they changed.
        event.target.value = ""
      }}
    />
  )
  return (
    <div className='flex flex-col gap-2'>
      <div
        onDragOver={(event) => {
          event.preventDefault()
          setOver(true)
        }}
        onDragLeave={() => setOver(false)}
        onDrop={async (event) => {
          event.preventDefault()
          setOver(false)
          change(withMore(chosen, await droppedFrom(event.dataTransfer.items)))
        }}
        className={twMerge(
          "flex flex-col items-center gap-2 border border-dashed border-line-strong p-4",
          over && "border-forest-500 bg-tint",
        )}
      >
        <span className='text-sm text-muted'>{t("upload.drop")}</span>
        <div className='flex flex-wrap justify-center gap-2'>
          <Button onClick={() => files.current?.click()}>{t("upload.files")}</Button>
          <Button onClick={() => folder.current?.click()}>{t("upload.folder")}</Button>
        </div>
        {input(t("upload.files"), files, false)}
        {input(t("upload.folder"), folder, true)}
      </div>
      {chosen.length > 0 && (
        <div className='flex flex-col gap-1'>
          <div className='flex items-center justify-between gap-2'>
            <strong className='text-sm'>
              {t("catalog.files.count", { count: chosen.length })}, {size(bytes)}
            </strong>
            <Button onClick={() => change([])}>{t("upload.clear")}</Button>
          </div>
          <ul className='text-sm'>
            {chosen.slice(0, SHOWN).map(({ path }) => (
              <li key={path} className='wrap-anywhere'>
                <FileLabel path={path}>{path}</FileLabel>
              </li>
            ))}
            {chosen.length > SHOWN && (
              <li className='text-muted'>
                {t("publishing.folders.andMore", { count: chosen.length - SHOWN })}
              </li>
            )}
          </ul>
        </div>
      )}
      {!keep && !desktop && <p className='text-sm text-warn-ink'>{t("upload.openWay")}</p>}
    </div>
  )
}
