// The root "typescript" package is the native compiler, which ships no JS
// API. The eslint toolchain (@typescript-eslint, astro-eslint-parser) needs
// the JS-API build, installed under the "typescript-eslint-runtime" alias.
// Linking it into each consumer's nested node_modules makes their
// require("typescript") resolve to the JS-API build while tsc stays native.
import fs from "node:fs"
import path from "node:path"
import process from "node:process"

const root = path.resolve(import.meta.dirname, "..")
const target = path.join(root, "node_modules", "typescript-eslint-runtime")

// The alias is a devDependency; production installs have no linting
// toolchain, so there is nothing to link.
if (!fs.existsSync(target)) process.exit(0)

for (const scope of [
  "@typescript-eslint",
  "astro-eslint-parser",
  "eslint-plugin-astro",
  "ts-api-utils",
]) {
  const base = path.join(root, "node_modules", scope, "node_modules")
  const link = path.join(base, "typescript")
  fs.mkdirSync(base, { recursive: true })
  fs.rmSync(link, { recursive: true, force: true })
  fs.symlinkSync(path.relative(base, target), link, "dir")
}
