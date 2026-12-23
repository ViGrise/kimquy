import i18n from "@/i18n"
import { systemLanguage } from "@/i18n/constant"
import { useAppearanceStore } from "@/stores/useAppearanceStore"

const prefersDark = () => window.matchMedia?.("(prefers-color-scheme: dark)")

function apply() {
  const { theme, language } = useAppearanceStore.getState()
  const dark = theme === "dark" || (theme === "system" && !!prefersDark()?.matches)
  const spoken = language === "system" ? systemLanguage() : language
  const page = document.documentElement
  page.dataset.theme = dark ? "dark" : "light"
  page.lang = spoken
  if (i18n.language !== spoken) void i18n.changeLanguage(spoken)
}

/** Shows the page in the theme and language chosen, and follows both. Returns how to stop. */
export function followAppearance(): () => void {
  apply()
  const stop = useAppearanceStore.subscribe(apply)
  const system = prefersDark()
  system?.addEventListener("change", apply)
  window.addEventListener("languagechange", apply)
  return () => {
    stop()
    system?.removeEventListener("change", apply)
    window.removeEventListener("languagechange", apply)
  }
}
