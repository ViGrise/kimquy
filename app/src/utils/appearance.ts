import { speak } from "@/i18n"
import { systemLanguage } from "@/i18n/constant"
import { useAppearanceStore } from "@/stores/useAppearanceStore"

const prefersDark = () => window.matchMedia?.("(prefers-color-scheme: dark)")

/** The language chosen, or the one of the system. */
export function chosenLanguage() {
  const { language } = useAppearanceStore.getState()
  return language === "system" ? systemLanguage() : language
}

function apply() {
  const { theme } = useAppearanceStore.getState()
  const dark = theme === "dark" || (theme === "system" && !!prefersDark()?.matches)
  document.documentElement.dataset.theme = dark ? "dark" : "light"
  void speak(chosenLanguage())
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
