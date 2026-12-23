// Shared configuration
export enum LOCALE {
  EN_US = "en-US",
  VI_VN = "vi-VN",
}

export const defaultLanguage = LOCALE.EN_US

export const supportedLanguages: string[] = Object.values(LOCALE)

/** Each language in its own words. */
export const LANGUAGE_NAMES: Record<LOCALE, string> = {
  [LOCALE.EN_US]: "English",
  [LOCALE.VI_VN]: "Tiếng Việt",
}

/** The first language of the system that the app speaks. */
export function systemLanguage(wanted: readonly string[] = navigator.languages): LOCALE {
  for (const one of wanted) {
    const spoken = one.toLowerCase().split("-")[0]
    const found = Object.values(LOCALE).find((locale) => locale.startsWith(`${spoken}-`))
    if (found) return found
  }
  return defaultLanguage
}
