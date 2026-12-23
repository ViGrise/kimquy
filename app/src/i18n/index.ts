import i18next, { type InitOptions } from "i18next"
import { initReactI18next } from "react-i18next"
import { type LOCALE, defaultLanguage, supportedLanguages } from "./constant"
import enUS from "./locales/en-US.json"

/** The texts of the other languages, each loaded when it is first spoken. */
const TEXTS = import.meta.glob<Record<string, string>>(
  ["./locales/*.json", "!./locales/en-US.json"],
  { import: "default" },
)

export const i18nConfig: InitOptions = {
  lng: defaultLanguage,
  fallbackLng: defaultLanguage,
  supportedLngs: supportedLanguages,
  load: "currentOnly",
  interpolation: { escapeValue: false },
  // The files hold one flat list of keys such as "common.close".
  keySeparator: false,
  resources: { [defaultLanguage]: { translation: enUS } },
  initAsync: false,
}

if (!i18next.isInitialized) {
  void i18next.use(initReactI18next).init(i18nConfig)
}

let wanted: LOCALE = defaultLanguage

/** Loads the texts of `language` and shows them, unless another was asked for since. */
export async function speak(language: LOCALE): Promise<void> {
  wanted = language
  if (!i18next.hasResourceBundle(language, "translation")) {
    try {
      const texts = await TEXTS[`./locales/${language}.json`]?.()
      i18next.addResourceBundle(language, "translation", texts)
    } catch {
      // The texts could not be fetched; the page stays readable as it is.
      return
    }
  }
  if (wanted !== language) return
  await i18next.changeLanguage(language)
  document.documentElement.lang = language
}

export default i18next
