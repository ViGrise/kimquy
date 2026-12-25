import { useState } from "react"
import { useTranslation } from "react-i18next"
import { JoinForm } from "@/components/JoinForm"
import { NodeName } from "@/components/NodeName"
import { PeerAddress, addressText } from "@/components/PeerAddress"
import { QrCode } from "@/components/QrCode"
import {
  ActionButton,
  Button,
  Loading,
  Modal,
  Panel,
  PanelTitle,
  Pill,
  Problem,
  Spinner,
} from "@/components/ui"
import { useCopy } from "@/hooks/useCopy"
import { useNode, useSeeds } from "@/services/node/node.hook"
import type { Seed } from "@/services/node/node.type"
import { optionValue, useOptions, useSetOptions } from "@/services/options/options.hook"
import { ago } from "@/utils/format"
import { listOf } from "@/utils/options"

/** The invite of this node, and those it joined the network through. */
export function Invites() {
  const { t } = useTranslation()
  const { overview } = useNode()
  const copy = useCopy()
  const [code, setCode] = useState(false)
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
              <div className='flex flex-wrap gap-1.5'>
                <Button
                  look='main'
                  onClick={() => copy(overview.invite ?? "", t("layout.invite.copied"))}
                >
                  {t("layout.invite.copy")}
                </Button>
                <Button onClick={() => setCode(true)}>{t("network.invite.code")}</Button>
              </div>
              {code && (
                <Modal title={t("network.invite.title")} close={() => setCode(false)}>
                  <QrCode text={overview.invite} label={t("network.invite.title")} />
                  <p className='mt-3 text-sm text-muted'>{t("network.invite.note")}</p>
                </Modal>
              )}
            </div>
          ) : (
            <p className='text-muted'>{t("network.invite.none")}</p>
          )}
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
  const [removing, setRemoving] = useState<Seed>()
  return (
    <Panel>
      <div className='flex items-start justify-between gap-3'>
        <PanelTitle note={t("network.seeds.note")}>{t("network.seeds.title")}</PanelTitle>
        <div className='flex shrink-0 flex-col items-end gap-1'>
          <Button loading={seeds.isFetching} onClick={() => void seeds.refetch()}>
            {t(seeds.isFetching ? "network.seeds.checking" : "network.seeds.again")}
          </Button>
          {seeds.dataUpdatedAt > 0 && !seeds.isFetching && (
            <span role='status' className='text-xs text-muted'>
              {t("network.seeds.checked", { ago: ago(seeds.dataUpdatedAt / 1000) })}
            </span>
          )}
        </div>
      </div>
      {seeds.error && <Problem>{seeds.error.message}</Problem>}
      {seeds.isPending && <Loading text={t("network.seeds.asking")} />}
      {seeds.data?.length === 0 && <p className='text-muted'>{t("network.seeds.none")}</p>}
      <ul>
        {seeds.data?.map((seed) => (
          <li
            key={seed.seed}
            className='flex items-center justify-between gap-3 border-t border-line-soft py-2'
          >
            <SeedNodes seed={seed} asking={seeds.isFetching} />
            {seed.builtIn ? (
              <span className='shrink-0'>
                <Pill tone='neutral'>{t("network.seeds.builtIn")}</Pill>
              </span>
            ) : (
              <Button className='shrink-0' onClick={() => setRemoving(seed)}>
                {t("network.seeds.remove")}
              </Button>
            )}
          </li>
        ))}
      </ul>
      {removing && <RemoveDialog seed={removing} close={() => setRemoving(undefined)} />}
    </Panel>
  )
}

function RemoveDialog({ seed, close }: { seed: Seed; close: () => void }) {
  const { t } = useTranslation()
  const seeds = useSeeds()
  const options = useOptions()
  const set = useSetOptions()
  const own = listOf(optionValue(options.data, "network.seeds"))
  const node = seed.nodes[0]
  const name = seed.seed.startsWith("kimquy1:")
    ? (addressText(node?.route ?? null) ?? node?.publicKey.slice(0, 12) ?? "")
    : seed.seed
  return (
    <Modal title={t("network.seeds.removeTitle", { name })} close={close}>
      <p className='mb-4'>{t("network.seeds.removeText")}</p>
      <div className='flex justify-end gap-2'>
        <Button onClick={close}>{t("common.cancel")}</Button>
        <ActionButton
          look='danger'
          disabled={!options.data}
          action={async () => {
            await set.mutateAsync({
              options: { "network.seeds": own.filter((other) => other !== seed.seed) },
              done: t("network.seeds.removed"),
            })
            void seeds.refetch()
            close()
          }}
        >
          {t("network.seeds.removeSubmit")}
        </ActionButton>
      </div>
    </Modal>
  )
}

function SeedNodes({ seed, asking }: { seed: Seed; asking: boolean }) {
  const { t } = useTranslation()
  const named = !seed.seed.startsWith("kimquy1:")
  return (
    <div className='flex min-w-0 flex-1 flex-col gap-2'>
      {named && <strong className='font-semibold break-all'>{seed.seed}</strong>}
      {seed.nodes.length === 0 && (
        <span className='text-sm text-muted'>{t("network.seeds.unresolved")}</span>
      )}
      {seed.nodes.map((node) => (
        <div
          key={node.publicKey}
          className='grid grid-cols-[84px_minmax(0,1fr)] items-start gap-x-2.5 gap-y-0.5 md:grid-cols-[84px_minmax(0,320px)_1fr] md:items-center'
        >
          <span className='pt-0.5 md:pt-0'>
            {asking ? (
              <Pill tone='quiet'>
                <Spinner size={10} className='me-1' />
                {t("network.seeds.asked")}
              </Pill>
            ) : (
              <Pill tone={node.answered ? "good" : "bad"}>
                {t(node.answered ? "network.seeds.answers" : "network.seeds.away")}
              </Pill>
            )}
          </span>
          <span className='font-semibold'>
            <PeerAddress route={node.route} country={node.country} />
          </span>
          <span className='text-sm max-md:col-start-2'>
            <NodeName publicKey={node.publicKey} />
          </span>
        </div>
      ))}
    </div>
  )
}
