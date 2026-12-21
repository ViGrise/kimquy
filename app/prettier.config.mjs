import prettierConfigStandard from "prettier-config-standard" with { type: "json" }

/** @type {import("prettier").Config} */
export default {
  ...prettierConfigStandard,
  plugins: ["prettier-plugin-astro", "@trivago/prettier-plugin-sort-imports"],
  overrides: [
    {
      files: "*.astro",
      options: {
        parser: "astro",
        printWidth: 100,
        tabWidth: 2,
        useTabs: false,
        semi: false,
        singleQuote: false,
        trailingComma: "all",
        arrowParens: "always",
        importOrder: ["^react", "^@ionic", "^@capacitor", "^@[/]", "^[./]"],
        importOrderSeparation: false,
        importOrderSortSpecifiers: true,
      },
    },
  ],
  printWidth: 100,
  tabWidth: 2,
  useTabs: false,
  semi: false,
  singleQuote: false,
  trailingComma: "all",
  arrowParens: "always",
  importOrder: ["^react", "^@ionic", "^@capacitor", "^@[/]", "^[./]"],
  importOrderSeparation: false,
  importOrderSortSpecifiers: true,
}
