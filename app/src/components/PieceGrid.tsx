import { twMerge } from "tailwind-merge"
import { useTranslation } from "react-i18next"

/** Each piece of the weakest file as a square, on a dark ground. */
export function PieceGrid({ live, all }: { live: number; all: number }) {
  const { t } = useTranslation()
  return (
    <div
      role='img'
      aria-label={t("common.pieces.grid", { live, all })}
      className='grid grid-cols-20 gap-1 max-lg:grid-cols-10'
    >
      {Array.from({ length: all }, (_, i) => (
        <span
          key={i}
          className={twMerge(
            "h-6",
            i < live ? "bg-mint-200" : "border border-dashed border-[#6f9a7e]",
          )}
        />
      ))}
    </div>
  )
}
