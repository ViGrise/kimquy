import { twMerge } from "tailwind-merge"
import { useId } from "react"
import { useTranslation } from "react-i18next"
import { Link, NavLink, useMatch } from "react-router"
import { Icon, type IconName, Mark, SelectBox } from "@/components/ui"
import { ROUTER } from "@/config/router"
import { LANGUAGE_NAMES, LOCALE } from "@/i18n/constant"
import { useGuestClient } from "@/providers/GuestProvider"
import { type Theme, useAppearanceStore } from "@/stores/useAppearanceStore"

/** The themes in the order a button goes through them. */
const THEMES: Record<Theme, { icon: IconName; next: Theme }> = {
  system: { icon: "screen", next: "light" },
  light: { icon: "sun", next: "dark" },
  dark: { icon: "moon", next: "system" },
}

/** The name of the node, its pages for guests, and how they look. */
export function Header() {
  const { t } = useTranslation()
  const { name, showsNode } = useGuestClient()
  const inCatalog = useMatch(ROUTER.CATALOG) !== null
  const { theme, language, change } = useAppearanceStore()
  const id = useId()
  const look = `${t("settings.app.theme")}: ${t(`settings.app.themes.${theme}`)}`
  return (
    <header className='flex flex-wrap items-center gap-x-5 gap-y-1.5 max-md:gap-x-3 bg-forest-950 px-page py-2 text-[#f2f7f2]'>
      <Link to={ROUTER.OVERVIEW} className='flex min-w-0 items-center gap-2.5 max-md:flex-1'>
        <Mark />
        <strong className='truncate font-display text-xl font-bold'>
          <bdi>{name ?? "Kimquy"}</bdi>
        </strong>
      </Link>
      {showsNode && (
        <nav aria-label={t("layout.nav.label")} className='flex max-md:order-last max-md:w-full'>
          {[
            [ROUTER.OVERVIEW, t("overview.title")],
            [ROUTER.CATALOGS, t("catalogs.title")],
          ].map(([to = "", text]) => (
            <NavLink
              key={to}
              to={to}
              end
              className={({ isActive }) =>
                twMerge(
                  "min-h-control content-center px-3 text-sm font-semibold hover:bg-forest-850",
                  (isActive || (inCatalog && to === ROUTER.CATALOGS)) && "bg-forest-750",
                )
              }
            >
              {text}
            </NavLink>
          ))}
        </nav>
      )}
      <div className='ms-auto flex shrink-0 items-center gap-1.5'>
        <button
          type='button'
          aria-label={look}
          title={look}
          onClick={() => change({ theme: THEMES[theme].next })}
          className='grid size-control place-items-center border border-forest-700 hover:bg-forest-850'
        >
          <Icon name={THEMES[theme].icon} />
        </button>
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
          icon='globe'
          compact
          className='w-42 border-forest-700 bg-transparent hover:bg-forest-850 max-md:w-15'
        />
      </div>
    </header>
  )
}
