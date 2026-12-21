import { type FormEvent, useState } from "react"
import { useTranslation } from "react-i18next"
import { Button, Field, Problem } from "@/components/ui"
import { optionValue, useOptions, useSetOptions } from "@/services/options/options.hook"
import { listOf } from "@/utils/options"

/** Adds the invite of another node, through which this one joins. */
export function JoinForm() {
  const { t } = useTranslation()
  const options = useOptions()
  const set = useSetOptions()
  const [invite, setInvite] = useState("")
  const submit = async (event: FormEvent) => {
    event.preventDefault()
    const seeds = listOf(optionValue(options.data, "network.seeds"))
    await set
      .mutateAsync({
        options: { "network.seeds": [...new Set([...seeds, invite.trim()])] },
        done: t("network.join.done"),
      })
      .then(() => setInvite(""))
      .catch(() => {})
  }
  return (
    <form onSubmit={submit} className='flex flex-col gap-2'>
      <Field
        label={t("network.join.invite")}
        placeholder={t("network.join.invitePlaceholder")}
        value={invite}
        onChange={(e) => setInvite(e.target.value)}
      />
      <div>
        <Button
          type='submit'
          look='main'
          loading={set.isPending}
          disabled={!options.data || !invite.trim().startsWith("kimquy1:")}
        >
          {t("network.join.submit")}
        </Button>
      </div>
      {set.error && <Problem>{set.error.message}</Problem>}
    </form>
  )
}
