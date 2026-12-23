import { useState } from "react"
import { useTranslation } from "react-i18next"
import { Button, Field, Note, Panel, PanelTitle, Problem } from "@/components/ui"
import { useNode } from "@/services/node/node.hook"
import { isPrivateWay } from "@/utils/files"

/** The access token in `text`, which may be the whole address that the node printed. */
const tokenIn = (text: string) =>
  text
    .trim()
    .match(/(?:^|#)([0-9a-f]{64})$/i)?.[1]
    ?.toLowerCase()

/** Asks for the access token, which each new shell needs. */
export function AskToken({ open, problem }: { open: (token: string) => void; problem?: string }) {
  const { t } = useTranslation()
  const { store } = useNode().state
  const [typed, setTyped] = useState("")
  const token = tokenIn(typed)
  const separator = store.includes("\\") ? "\\" : "/"
  return (
    <Panel>
      <PanelTitle>{t("terminal.ask.title")}</PanelTitle>
      <form
        className='flex max-w-xl flex-col items-start gap-3'
        onSubmit={(event) => {
          event.preventDefault()
          if (token) open(token)
        }}
      >
        <p>{t("terminal.ask.text")}</p>
        {!isPrivateWay(window.location.origin) && (
          <Note tone='warn' title={t("terminal.openWay.title")}>
            <p>{t("terminal.openWay.text")}</p>
          </Note>
        )}
        <div className='w-full'>
          <Field
            label={t("terminal.ask.token")}
            type='password'
            required
            value={typed}
            onChange={(event) => setTyped(event.target.value)}
          />
          <p className='mt-1 text-sm text-muted'>
            {t("terminal.ask.where")}{" "}
            <code className='break-all'>{`${store}${separator}web-token`}</code>
          </p>
        </div>
        {typed.trim() && !token && <p className='text-sm text-muted'>{t("terminal.ask.form")}</p>}
        {problem && <Problem>{problem}</Problem>}
        <Button type='submit' look='main' disabled={!token}>
          {t("terminal.ask.open")}
        </Button>
      </form>
    </Panel>
  )
}
