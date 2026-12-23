// Shared configuration
/** In the order people choose from. */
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

/** The language and the script of a tag, also where the tag leaves the script out. */
const writing = (tag: string) => new Intl.Locale(tag).maximize()

/** The locale that numbers are written in: that of the language, with the digits 0 to 9. */
export const numberLocale = (language: string) => `${language}-u-nu-latn`

/** The first language of the system that the app speaks. */
export function systemLanguage(wanted: readonly string[] = navigator.languages): LOCALE {
  for (const one of wanted) {
    const { language, script } = writing(one)
    const spoken = Object.values(LOCALE).filter((locale) => writing(locale).language === language)
    const found = spoken.find((locale) => writing(locale).script === script) ?? spoken[0]
    if (found) return found
  }
  return defaultLanguage
}
