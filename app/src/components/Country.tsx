import { useTranslation } from "react-i18next"

const FLAGS = import.meta.glob<string>("/node_modules/country-flag-icons/3x2/??.svg", {
  query: "?url",
  import: "default",
  eager: true,
})

const flagOf = (country: string) => FLAGS[`/node_modules/country-flag-icons/3x2/${country}.svg`]

/** The name of a country in the page's language, from its ISO 3166-1 alpha-2 code. */
export function useCountryName(): (country: string) => string {
  const { i18n } = useTranslation()
  const names = new Intl.DisplayNames([i18n.language], { type: "region" })
  return (country) => {
    try {
      return names.of(country) ?? country
    } catch {
      return country
    }
  }
}

/** A country's flag and name. */
export function Country({ code }: { code: string }) {
  const name = useCountryName()
  const flag = flagOf(code)
  return (
    <span className='inline-flex items-center gap-1.5 whitespace-nowrap'>
      {flag && (
        <img
          src={flag}
          alt=''
          width={18}
          height={12}
          loading='lazy'
          className='shrink-0 outline outline-ink/15'
        />
      )}
      {name(code)}
    </span>
  )
}
