import { useTranslation } from "react-i18next"
import { JoinForm } from "@/components/JoinForm"
import { PeerAddress } from "@/components/PeerAddress"
import { Button, Loading, Panel, PanelTitle, Pill, Problem } from "@/components/ui"
import { useCopy } from "@/hooks/useCopy"
import { useNode, useSeeds } from "@/services/node/node.hook"
import type { Seed } from "@/services/node/node.type"
import { optionValue, useOptions, useSetOptions } from "@/services/options/options.hook"
import { listOf } from "@/utils/options"

/** The invite of this node, and those it joined the network through. */
export function Invites() {
  const { t } = useTranslation()
  const { overview } = useNode()
  const copy = useCopy()
  return (
    <>
      <div className='flex flex-wrap items-start gap-2.5'>
        <Panel className='flex-[1_1_340px]'>
          <PanelTitle note={t("network.invite.note")}>{t("network.invite.title")}</PanelTitle>
          {overview.invite ? (
            <div className='flex flex-col gap-2'>
              <code className='max-h-28 overflow-y-auto bg-paper p-2.5 text-sm break-all'>
                {overview.invite}
              </code>
              <div>
                <Button
                  look='main'
                  onClick={() => copy(overview.invite ?? "", t("layout.invite.copied"))}
                >
                  {t("layout.invite.copy")}
                </Button>
              </div>
            </div>
          ) : (
            <p className='text-muted'>{t("network.invite.none")}</p>
          )}
          <div className='mt-3 border-t border-line-soft pt-2.5'>
            <h3 className='text-sm font-semibold'>{t("network.nodeId")}</h3>
            <code className='block text-sm break-all text-muted'>{overview.publicKey}</code>
          </div>
        </Panel>
        <Panel className='flex-[1_1_340px]'>
          <PanelTitle note={t("overview.first.joinNote")}>{t("network.join.title")}</PanelTitle>
          <JoinForm />
        </Panel>
      </div>
      <Seeds />
    </>
  )
}

/** The invites and names in use, with which of their nodes answer. */
function Seeds() {
  const { t } = useTranslation()
  const seeds = useSeeds()
  const options = useOptions()
  const set = useSetOptions()
  const own = listOf(optionValue(options.data, "network.seeds"))
  const remove = (seed: string) =>
    set.mutate(
      {
        options: { "network.seeds": own.filter((other) => other !== seed) },
        done: t("network.seeds.removed"),
      },
      { onSuccess: () => void seeds.refetch() },
    )
  return (
    <Panel>
      <div className='flex flex-wrap items-start justify-between gap-3'>
        <PanelTitle note={t("network.seeds.note")}>{t("network.seeds.title")}</PanelTitle>
        <Button loading={seeds.isFetching} onClick={() => void seeds.refetch()}>
          {t("network.seeds.again")}
        </Button>
      </div>
      {seeds.error && <Problem>{seeds.error.message}</Problem>}
      {set.error && <Problem>{set.error.message}</Problem>}
      {seeds.isPending && <Loading text={t("network.seeds.asking")} />}
      {seeds.data?.length === 0 && <p className='text-muted'>{t("network.seeds.none")}</p>}
      <ul>
        {seeds.data?.map((seed) => (
          <li
            key={seed.seed}
            className='flex items-start justify-between gap-3 border-b border-line-soft py-2 last:border-0'
          >
            <SeedNodes seed={seed} />
            {seed.builtIn ? (
              <Pill tone='neutral'>{t("network.seeds.builtIn")}</Pill>
            ) : (
              <Button
                loading={
                  set.isPending &&
                  !listOf(set.variables?.options["network.seeds"]).includes(seed.seed)
                }
                disabled={!options.data}
                onClick={() => remove(seed.seed)}
              >
                {t("network.seeds.remove")}
              </Button>
            )}
          </li>
        ))}
      </ul>
    </Panel>
  )
}

function SeedNodes({ seed }: { seed: Seed }) {
  const { t } = useTranslation()
  const named = !seed.seed.startsWith("kimquy1:")
  return (
    <div className='flex min-w-0 flex-1 flex-col gap-1'>
      {named && <strong className='font-semibold break-all'>{seed.seed}</strong>}
      {seed.nodes.length === 0 && (
        <span className='text-sm text-muted'>{t("network.seeds.unresolved")}</span>
      )}
      {seed.nodes.map((node) => (
        <span key={node.publicKey} className='flex flex-wrap items-center gap-x-3 gap-y-1'>
          <Pill tone={node.answered ? "good" : "bad"}>
            {t(node.answered ? "network.seeds.answers" : "network.seeds.away")}
          </Pill>
          <span className='font-semibold'>
            <PeerAddress route={node.route} country={node.country} />
          </span>
          <code className='text-sm text-muted' title={node.publicKey}>
            {node.publicKey.slice(0, 12)}
          </code>
        </span>
      ))}
    </div>
  )
}
