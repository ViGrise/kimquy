import i18next, { type InitOptions } from "i18next"
import { initReactI18next } from "react-i18next"
import { defaultLanguage, supportedLanguages } from "./constant"
import enUS from "./locales/en-US.json"

export const i18nConfig: InitOptions = {
  lng: defaultLanguage,
  fallbackLng: defaultLanguage,
  supportedLngs: supportedLanguages,
  load: "currentOnly",
  interpolation: { escapeValue: false },
  // The file holds one flat list of keys such as "common.close".
  keySeparator: false,
  resources: { [defaultLanguage]: { translation: enUS } },
  initAsync: false,
}

if (!i18next.isInitialized) {
  void i18next.use(initReactI18next).init(i18nConfig)
}

export default i18next
