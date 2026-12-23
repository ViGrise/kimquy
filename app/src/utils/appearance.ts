import { useAppearanceStore } from "@/stores/useAppearanceStore"

const prefersDark = () => window.matchMedia?.("(prefers-color-scheme: dark)")

function apply() {
  const { theme } = useAppearanceStore.getState()
  const dark = theme === "dark" || (theme === "system" && !!prefersDark()?.matches)
  document.documentElement.dataset.theme = dark ? "dark" : "light"
}

/** Shows the page in the theme chosen, and follows it. Returns how to stop. */
export function followAppearance(): () => void {
  apply()
  const stop = useAppearanceStore.subscribe(apply)
  const system = prefersDark()
  system?.addEventListener("change", apply)
  return () => {
    stop()
    system?.removeEventListener("change", apply)
  }
}
