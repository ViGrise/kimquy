import i18next, { type InitOptions } from "i18next"
import { initReactI18next } from "react-i18next"
import { type LOCALE, defaultLanguage, numberLocale, supportedLanguages } from "./constant"
import enUS from "./locales/en-US.json"

/** The texts of the other languages, each loaded when it is first spoken. */
const TEXTS = import.meta.glob<Record<string, string>>(
  ["./locales/*.json", "!./locales/en-US.json"],
  { import: "default" },
)

/** Puts values in without direction marks, for file names and texts that have their own. */
export const AS_IS = { interpolation: { escapeValue: false } }

/** A value that keeps its own direction. Numbers have none, so signs between them stay between. */
const isolated = (value: string) => (/\p{L}/u.test(value) ? `\u2068${value}\u2069` : value)

export const i18nConfig: InitOptions = {
  lng: defaultLanguage,
  fallbackLng: defaultLanguage,
  supportedLngs: supportedLanguages,
  load: "currentOnly",
  // React escapes the texts; this keeps names and paths apart from the text
  // around them where that runs the other way.
  interpolation: { escape: (value) => (i18next.dir() === "rtl" ? isolated(value) : value) },
  // The files hold one flat list of keys such as "common.close".
  keySeparator: false,
  resources: { [defaultLanguage]: { translation: enUS } },
  initAsync: false,
}

if (!i18next.isInitialized) {
  void i18next.use(initReactI18next).init(i18nConfig)
  i18next.services.formatter?.add("number", (value: number, language) =>
    value.toLocaleString(numberLocale(language ?? defaultLanguage)),
  )
}

/**
 * `texts` with the general form of each counted text under its bare key too,
 * which i18next takes before it turns to English. The system's plural rules
 * change between versions and may ask for a form that a language file lacks.
 */
function withGeneralForms(texts: Record<string, string> = {}): Record<string, string> {
  const general = Object.entries(texts)
    .filter(([key]) => key.endsWith("_other"))
    .map(([key, text]) => [key.slice(0, -"_other".length), text])
  return { ...Object.fromEntries(general), ...texts }
}

let wanted: LOCALE = defaultLanguage

/** Loads the texts of `language` and shows them, unless another was asked for since. */
export async function speak(language: LOCALE): Promise<void> {
  wanted = language
  if (!i18next.hasResourceBundle(language, "translation")) {
    try {
      const texts = await TEXTS[`./locales/${language}.json`]?.()
      i18next.addResourceBundle(language, "translation", withGeneralForms(texts))
    } catch {
      // The texts could not be fetched; the page stays readable as it is.
      return
    }
  }
  if (wanted !== language) return
  await i18next.changeLanguage(language)
  document.documentElement.lang = language
  document.documentElement.dir = i18next.dir(language)
}

export default i18next
