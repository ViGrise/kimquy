// Shared configuration
/** In the order people choose from. */
export enum LOCALE {
  ID_ID = "id-ID",
  MS_MY = "ms-MY",
  CS_CZ = "cs-CZ",
  DA_DK = "da-DK",
  DE_DE = "de-DE",
  EN_US = "en-US",
  ES_ES = "es-ES",
  FIL_PH = "fil-PH",
  FR_FR = "fr-FR",
  IT_IT = "it-IT",
  SW_TZ = "sw-TZ",
  HU_HU = "hu-HU",
  NL_NL = "nl-NL",
  NB_NO = "nb-NO",
  PL_PL = "pl-PL",
  PT_BR = "pt-BR",
  PT_PT = "pt-PT",
  RO_RO = "ro-RO",
  FI_FI = "fi-FI",
  SV_SE = "sv-SE",
  VI_VN = "vi-VN",
  TR_TR = "tr-TR",
  EL_GR = "el-GR",
  RU_RU = "ru-RU",
  UK_UA = "uk-UA",
  HE_IL = "he-IL",
  AR = "ar",
  UR_PK = "ur-PK",
  FA_IR = "fa-IR",
  MR_IN = "mr-IN",
  HI_IN = "hi-IN",
  BN_BD = "bn-BD",
  TA_IN = "ta-IN",
  TE_IN = "te-IN",
  TH_TH = "th-TH",
  MY_MM = "my-MM",
  KM_KH = "km-KH",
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
  [LOCALE.MS_MY]: "Bahasa Melayu",
  [LOCALE.CS_CZ]: "Čeština",
  [LOCALE.DA_DK]: "Dansk",
  [LOCALE.DE_DE]: "Deutsch",
  [LOCALE.EN_US]: "English",
  [LOCALE.ES_ES]: "Español",
  [LOCALE.FIL_PH]: "Filipino",
  [LOCALE.FR_FR]: "Français",
  [LOCALE.IT_IT]: "Italiano",
  [LOCALE.SW_TZ]: "Kiswahili",
  [LOCALE.HU_HU]: "Magyar",
  [LOCALE.NL_NL]: "Nederlands",
  [LOCALE.NB_NO]: "Norsk bokmål",
  [LOCALE.PL_PL]: "Polski",
  [LOCALE.PT_BR]: "Português (Brasil)",
  [LOCALE.PT_PT]: "Português (Portugal)",
  [LOCALE.RO_RO]: "Română",
  [LOCALE.FI_FI]: "Suomi",
  [LOCALE.SV_SE]: "Svenska",
  [LOCALE.VI_VN]: "Tiếng Việt",
  [LOCALE.TR_TR]: "Türkçe",
  [LOCALE.EL_GR]: "Ελληνικά",
  [LOCALE.RU_RU]: "Русский",
  [LOCALE.UK_UA]: "Українська",
  [LOCALE.HE_IL]: "עברית",
  [LOCALE.AR]: "العربية",
  [LOCALE.UR_PK]: "اردو",
  [LOCALE.FA_IR]: "فارسی",
  [LOCALE.MR_IN]: "मराठी",
  [LOCALE.HI_IN]: "हिन्दी",
  [LOCALE.BN_BD]: "বাংলা",
  [LOCALE.TA_IN]: "தமிழ்",
  [LOCALE.TE_IN]: "తెలుగు",
  [LOCALE.TH_TH]: "ไทย",
  [LOCALE.MY_MM]: "မြန်မာ",
  [LOCALE.KM_KH]: "ខ្មែរ",
  [LOCALE.KO_KR]: "한국어",
  [LOCALE.JA_JP]: "日本語",
  [LOCALE.ZH_CN]: "简体中文",
  [LOCALE.ZH_TW]: "繁體中文",
}

/** The language, the script and the region of a tag, also where the tag leaves them out. */
const writing = (tag: string) => new Intl.Locale(tag).maximize()

/** The locale that numbers are written in: that of the language, with the digits 0 to 9. */
export const numberLocale = (language: string) => `${language}-u-nu-latn`

/** The first language of the system that the app speaks, as its region writes it if the app has that. */
export function systemLanguage(wanted: readonly string[] = navigator.languages): LOCALE {
  for (const one of wanted) {
    const { language, script, region } = writing(one)
    const spoken = Object.values(LOCALE).filter((locale) => writing(locale).language === language)
    const written = spoken.filter((locale) => writing(locale).script === script)
    const found =
      written.find((locale) => writing(locale).region === region) ?? written[0] ?? spoken[0]
    if (found) return found
  }
  return defaultLanguage
}
