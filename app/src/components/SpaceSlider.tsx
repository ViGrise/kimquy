import { type CSSProperties, useId } from "react"
import { useTranslation } from "react-i18next"
import { size } from "@/utils/format"

const GB = 1e9
/** The stops of the slider: fine at first, then coarse. */
const STOPS = [0, 1, 2, 5, 10, 20, 50, 100, 200, 500, 1000, 2000, 5000, 10_000].map((n) => n * GB)

export function nearestStop(bytes: number): number {
  let best = 0
  STOPS.forEach((stop, i) => {
    if (Math.abs(stop - bytes) < Math.abs((STOPS[best] ?? 0) - bytes)) best = i
  })
  return best
}

/** Chooses how much space to give a catalog. */
export function SpaceSlider({ bytes, change }: { bytes: number; change: (bytes: number) => void }) {
  const { t } = useTranslation()
  const id = useId()
  return (
    <div className='flex flex-col'>
      <div className='flex justify-between gap-3'>
        <label htmlFor={id}>{t("common.space.label")}</label>
        <strong className='font-bold'>{bytes === 0 ? t("common.space.none") : size(bytes)}</strong>
      </div>
      <input
        id={id}
        type='range'
        min={0}
        max={STOPS.length - 1}
        value={nearestStop(bytes)}
        aria-valuetext={size(bytes)}
        style={
          { "--filled": `${(nearestStop(bytes) / (STOPS.length - 1)) * 100}%` } as CSSProperties
        }
        onChange={(e) => change(STOPS[Number(e.target.value)] ?? 0)}
        className='slider h-control w-full'
      />
    </div>
  )
}
