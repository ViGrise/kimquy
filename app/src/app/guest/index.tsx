import { useId } from "react"
import { useTranslation } from "react-i18next"
import { BrowserRouter, Link, Route, Routes } from "react-router"
import { Mark, SelectBox } from "@/components/ui"
import { ROUTER } from "@/config/router"
import { LANGUAGE_NAMES, LOCALE } from "@/i18n/constant"
import { GuestProvider, useGuestClient } from "@/providers/GuestProvider"
import type { GuestClient } from "@/services/guest/guest.type"
import { useAppearanceStore } from "@/stores/useAppearanceStore"
import { CatalogPage } from "./components/CatalogPage"
import { HomePage } from "./components/HomePage"

/** The pages for guests, who look at the catalogs a node shows and change nothing. */
export const GuestApp = ({ client }: { client: GuestClient }) => (
  <GuestProvider client={client}>
    <BrowserRouter>
      <div className='flex h-dvh flex-col'>
        <Header />
        <Routes>
          <Route path={ROUTER.CATALOG} element={<CatalogPage />} />
          <Route path={ROUTER.NOT_FOUND} element={<HomePage />} />
        </Routes>
      </div>
    </BrowserRouter>
  </GuestProvider>
)

function Header() {
  const { t } = useTranslation()
  const { name } = useGuestClient()
  const { language, change } = useAppearanceStore()
  const id = useId()
  return (
    <header className='flex items-center justify-between gap-3 bg-forest-950 px-page py-2 text-[#f2f7f2]'>
      <Link to={ROUTER.OVERVIEW} className='flex min-w-0 items-center gap-2.5'>
        <Mark />
        <strong className='truncate font-display text-xl font-bold'>
          <bdi>{name ?? "Kimquy"}</bdi>
        </strong>
      </Link>
      <span id={id} className='sr-only'>
        {t("settings.app.language")}
      </span>
      <SelectBox
        labelledBy={id}
        value={language}
        options={[
          ["system", t("settings.app.languageSystem")],
          ...Object.values(LOCALE).map((one): [string, string] => [one, LANGUAGE_NAMES[one]]),
        ]}
        change={(one) => change({ language: one as typeof language })}
        className='w-40 shrink-0 text-ink'
      />
    </header>
  )
}
