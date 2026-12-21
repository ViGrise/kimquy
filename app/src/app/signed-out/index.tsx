import { Trans, useTranslation } from "react-i18next"
import { Mark } from "@/components/ui"

export default function SignedOutPage() {
  const { t } = useTranslation()
  return (
    <main className='mx-auto flex min-h-screen max-w-xl flex-col justify-center gap-3 p-6'>
      <Mark />
      <h1 className='font-display text-2xl font-bold tracking-tight'>{t("signedOut.title")}</h1>
      <p className='text-muted'>
        <Trans i18nKey='signedOut.text' components={{ code: <code /> }} />
      </p>
    </main>
  )
}
