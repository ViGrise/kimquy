// Shared configuration
/** In the order people choose from. */
export enum LOCALE {
  ID_ID = "id-ID",
  CS_CZ = "cs-CZ",
  DE_DE = "de-DE",
  EN_US = "en-US",
  ES_ES = "es-ES",
  FR_FR = "fr-FR",
  IT_IT = "it-IT",
  NL_NL = "nl-NL",
  PL_PL = "pl-PL",
  PT_BR = "pt-BR",
  VI_VN = "vi-VN",
  TR_TR = "tr-TR",
  RU_RU = "ru-RU",
  UK_UA = "uk-UA",
  HE_IL = "he-IL",
  AR = "ar",
  UR_PK = "ur-PK",
  FA_IR = "fa-IR",
  HI_IN = "hi-IN",
  BN_BD = "bn-BD",
  TH_TH = "th-TH",
  KO_KR = "ko-KR",
  JA_JP = "ja-JP",
  ZH_CN = "zh-CN",
  ZH_TW = "zh-TW",
}

export const defaultLanguage = LOCALE.EN_US

export const supportedLanguages: string[] = Object.values(LOCALE)

/** Each language in its own words. */
export const LANGUAGE_NAMES: Record<LOCALE, string> = {
  [LOCALE.ID_ID]: "Bahasa Indonesia",
  [LOCALE.CS_CZ]: "Čeština",
  [LOCALE.DE_DE]: "Deutsch",
  [LOCALE.EN_US]: "English",
  [LOCALE.ES_ES]: "Español",
  [LOCALE.FR_FR]: "Français",
  [LOCALE.IT_IT]: "Italiano",
  [LOCALE.NL_NL]: "Nederlands",
  [LOCALE.PL_PL]: "Polski",
  [LOCALE.PT_BR]: "Português (Brasil)",
  [LOCALE.VI_VN]: "Tiếng Việt",
  [LOCALE.TR_TR]: "Türkçe",
  [LOCALE.RU_RU]: "Русский",
  [LOCALE.UK_UA]: "Українська",
  [LOCALE.HE_IL]: "עברית",
  [LOCALE.AR]: "العربية",
  [LOCALE.UR_PK]: "اردو",
  [LOCALE.FA_IR]: "فارسی",
  [LOCALE.HI_IN]: "हिन्दी",
  [LOCALE.BN_BD]: "বাংলা",
  [LOCALE.TH_TH]: "ไทย",
  [LOCALE.KO_KR]: "한국어",
  [LOCALE.JA_JP]: "日本語",
  [LOCALE.ZH_CN]: "简体中文",
  [LOCALE.ZH_TW]: "繁體中文",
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
