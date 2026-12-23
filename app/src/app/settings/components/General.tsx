import type { ReactNode } from "react"
import { useTranslation } from "react-i18next"
import { Button } from "@/components/ui"
import { useCopy } from "@/hooks/useCopy"
import { useNode } from "@/services/node/node.hook"
import { OwnName } from "./OwnName"

/** The name of the node and where it keeps its files. */
export function General() {
  const { t } = useTranslation()
  const { overview, state } = useNode()
  const copy = useCopy()
  return (
    <div className='max-w-2xl'>
      <section className='flex min-w-0 flex-col gap-3'>
        <h2 className='font-display text-lg font-bold'>{t("settings.node.title")}</h2>
        <OwnName />
        <dl className='grid grid-cols-[max-content_minmax(0,1fr)] gap-x-5 gap-y-1.5'>
          <Fact name={t("network.nodeId")}>
            <span className='flex items-start gap-2'>
              <code className='min-w-0 flex-1 text-sm break-all'>{overview.publicKey}</code>
              <Button
                className='shrink-0'
                onClick={() => copy(overview.publicKey, t("settings.node.copied"))}
              >
                {t("settings.node.copy")}
              </Button>
            </span>
          </Fact>
          <Fact name={t("settings.version")}>{state.version}</Fact>
          <Fact name={t("settings.mode.file")}>{state.config}</Fact>
          <Fact name={t("settings.store")}>{state.store}</Fact>
        </dl>
      </section>
    </div>
  )
}

const Fact = ({ name, children }: { name: string; children: ReactNode }) => (
  <>
    <dt className='text-muted'>{name}</dt>
    <dd className='break-all'>{children}</dd>
  </>
)
