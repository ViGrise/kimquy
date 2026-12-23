import { useTranslation } from "react-i18next"
import type { Spread } from "@/services/node/node.type"
import { size } from "@/utils/format"

/** From the best to the worst, with their colors. */
const KINDS: [kind: keyof Spread, color: string][] = [
  ["enough", "bg-forest-500"],
  ["below", "bg-warn"],
  ["critical", "bg-bad"],
  ["lost", "bg-bad-ink"],
  ["unknown", "bg-muted"],
]

/** How files spread over enough, few and too few live pieces, as a bar with its legend. */
export function SpreadBar({ spread, checked }: { spread: Spread; checked: number }) {
  const { t } = useTranslation()
  const kinds = KINDS.filter(([kind]) => spread[kind].count > 0)
  return (
    <>
      <div aria-hidden='true' className='flex h-4 gap-px overflow-hidden bg-empty'>
        {kinds.map(([kind, color]) => (
          <span
            key={kind}
            className={`min-w-1 ${color}`}
            style={{ width: `${(spread[kind].count / checked) * 100}%` }}
          />
        ))}
      </div>
      <ul className='mt-2 flex flex-wrap gap-x-6 gap-y-1'>
        {kinds.map(([kind, color]) => (
          <li key={kind} className='flex items-baseline gap-2'>
            <span className={`size-2.5 shrink-0 ${color}`} />
            <span>{t(`catalog.health.is.${kind}`)}</span>
            <span className='text-sm text-muted tabular-nums'>
              {t("catalog.health.files", {
                count: spread[kind].count,
                size: size(spread[kind].bytes),
              })}
            </span>
          </li>
        ))}
      </ul>
    </>
  )
}
