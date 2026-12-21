import { fixupPluginRules } from "@eslint/compat"
import { FlatCompat } from "@eslint/eslintrc"
import js from "@eslint/js"
import typescriptEslint from "@typescript-eslint/eslint-plugin"
import tsParser from "@typescript-eslint/parser"
import eslintPluginAstro from "eslint-plugin-astro"
import react from "eslint-plugin-react"
import reactHooks from "eslint-plugin-react-hooks"
import { defineConfig } from "eslint/config"
import path from "node:path"
import { fileURLToPath } from "node:url"

const __filename = fileURLToPath(import.meta.url)
const __dirname = path.dirname(__filename)
const compat = new FlatCompat({
  baseDirectory: __dirname,
  recommendedConfig: js.configs.recommended,
  allConfig: js.configs.all,
})

export default defineConfig([
  // AppleDouble sidecars appear next to real sources on filesystems without
  // native extended attributes; they are binary and cannot be parsed.
  { ignores: ["**/._*", "dist/**", "src-tauri/**", ".astro/**"] },
  {
    ignores: ["**/*.astro"],
    extends: compat.extends(
      "prettier",
      "eslint:recommended",
      "plugin:@typescript-eslint/eslint-recommended",
      "plugin:@typescript-eslint/recommended",
    ),
    plugins: {
      "@typescript-eslint": typescriptEslint,
      react,
      "react-hooks": fixupPluginRules(reactHooks),
    },
    languageOptions: {
      globals: {
        document: true,
        global: true,
        window: true,
      },
      parser: tsParser,
      ecmaVersion: "latest",
      sourceType: "module",
      parserOptions: {
        tsconfigRootDir: __dirname,
      },
    },
    settings: {
      "import/resolver": {
        alias: [["@/", "./src/"]],
      },
    },
    rules: {
      "no-unused-vars": "off",
      quotes: ["warn", "double", { avoidEscape: true }],
      "no-console": "error",
      semi: ["error", "never"],
      "@typescript-eslint/ban-types": "off",
      "@typescript-eslint/no-explicit-any": "off",
      "@typescript-eslint/explicit-module-boundary-types": "off",
      "@typescript-eslint/no-empty-interface": [
        "off",
        {
          allowSingleExtends: false,
        },
      ],
      "@typescript-eslint/no-empty-object-type": [
        "off",
        {
          allowSingleExtends: false,
        },
      ],
      "@typescript-eslint/no-unused-vars": [
        "warn",
        {
          argsIgnorePattern: "^_",
          varsIgnorePattern: "^_",
          caughtErrorsIgnorePattern: "^_",
        },
      ],
    },
  },
  ...eslintPluginAstro.configs["flat/recommended"],
  {
    files: ["**/*.ts", "**/*.tsx"],
    rules: {
      "no-unused-vars": "off",
    },
  },
])
