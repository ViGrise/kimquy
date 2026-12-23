import { type FormEvent, useState } from "react"
import { useTranslation } from "react-i18next"
import { Button, Field, Note, Problem } from "@/components/ui"
import { useCheckSeed, useNode } from "@/services/node/node.hook"
import { optionValue, useOptions, useSetOptions } from "@/services/options/options.hook"
import { listOf } from "@/utils/options"

/** Adds the invite of another node, through which this one joins. */
export function JoinForm() {
  const { t } = useTranslation()
  const options = useOptions()
  const set = useSetOptions()
  const checkSeed = useCheckSeed()
  const { overview } = useNode()
  const [invite, setInvite] = useState("")
  /** Whether the node of the last invite answered, while it is asked and after. */
  const [joined, setJoined] = useState<"asking" | "yes" | "no">()
  const submit = async (event: FormEvent) => {
    event.preventDefault()
    const seeds = listOf(optionValue(options.data, "network.seeds"))
    const added = invite.trim()
    setJoined(undefined)
    try {
      await set.mutateAsync({
        options: { "network.seeds": [...new Set([...seeds, added])] },
        done: t("network.join.done"),
      })
      setInvite("")
      setJoined("asking")
      setJoined((await checkSeed(added)) ? "yes" : "no")
    } catch {
      // The form shows why the node refused the invite.
      setJoined(undefined)
    }
  }
  return (
    <form onSubmit={submit} className='flex flex-col gap-2'>
      <Field
        label={t("network.join.invite")}
        required
        placeholder={t("network.join.invitePlaceholder")}
        value={invite}
        onChange={(e) => setInvite(e.target.value)}
      />
      <div>
        <Button
          type='submit'
          look='main'
          loading={set.isPending || joined === "asking"}
          disabled={!options.data || !invite.trim().startsWith("kimquy1:")}
        >
          {t("network.join.submit")}
        </Button>
      </div>
      {joined === "yes" && (
        <Note tone='good' title={t("network.join.yes")}>
          <p>{t("network.contacts", { count: overview.contacts })}</p>
        </Note>
      )}
      {joined === "no" && (
        <Note tone='warn' title={t("network.join.no")}>
          <p>{t("network.join.noText")}</p>
        </Note>
      )}
      {set.error && <Problem>{set.error.message}</Problem>}
    </form>
  )
}
