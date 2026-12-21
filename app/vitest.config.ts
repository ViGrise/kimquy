import { fileURLToPath } from "node:url"
import { defineConfig } from "vitest/config"

export default defineConfig({
  esbuild: { jsx: "automatic" },
  define: { "import.meta.env.SAMPLE_DATA": "false" },
  resolve: {
    alias: {
      "@": fileURLToPath(new URL("./src", import.meta.url)),
    },
  },
  test: {
    environment: "jsdom",
    setupFiles: ["./src/test/setup.ts"],
    include: ["src/**/*.test.{ts,tsx}"],
    // AppleDouble sidecars appear next to real sources on filesystems without
    // native extended attributes; they are binary and cannot be parsed.
    exclude: ["**/._*"],
  },
})
