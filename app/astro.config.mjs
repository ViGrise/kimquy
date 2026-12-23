import react from "@astrojs/react"
import tailwindcss from "@tailwindcss/vite"
import { defineConfig } from "astro/config"

// `yarn dev` in a browser shows sample data. With KIMQUY_WEB set to the
// address of a node with `web.listen`, it talks to that node instead.
const node = process.env.KIMQUY_WEB

// Every path is a page of the app: the development server answers each
// navigation with the one page, as the node and the desktop app do.
function appPages() {
  return {
    name: "kimquy-app-pages",
    configureServer(server) {
      server.middlewares.use((req, _res, next) => {
        const page =
          req.headers.accept?.includes("text/html") &&
          !/^\/(@|api\/|node_modules\/|src\/)/.test(req.url ?? "")
        if (page) req.url = "/"
        next()
      })
    },
  }
}

// https://astro.build/config
export default defineConfig({
  output: "static",
  devToolbar: { enabled: false },
  server: { port: 5183 },
  build: {
    assets: "build",
    // The node and the desktop app serve the pages with a content security
    // policy that takes scripts and styles from files alone.
    inlineStylesheets: "never",
  },
  integrations: [react()],
  vite: {
    plugins: [tailwindcss(), appPages()],
    clearScreen: false,
    define: {
      "import.meta.env.SAMPLE_DATA": JSON.stringify(!node && process.env.NODE_ENV !== "production"),
    },
    server: {
      strictPort: true,
      watch: { ignored: ["**/src-tauri/**"] },
      proxy: node ? { "/api": { target: node, ws: true } } : undefined,
    },
    // The pages run in the webview of the system, and in any current browser.
    build: { target: "es2022", assetsInlineLimit: 0 },
  },
})
