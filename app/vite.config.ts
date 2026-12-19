/// <reference types="vitest/config" />
import tailwindcss from '@tailwindcss/vite';
import react from '@vitejs/plugin-react';
import { defineConfig } from 'vite';

// `npm run dev` in a browser shows sample data. With KIMQUY_WEB set to the
// address of a node with `web.listen`, it talks to that node instead.
const node = process.env.KIMQUY_WEB;

export default defineConfig({
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  define: { __SAMPLE_DATA__: JSON.stringify(!node && process.env.NODE_ENV !== 'production') },
  server: {
    port: 5183,
    strictPort: true,
    watch: { ignored: ['**/src-tauri/**'] },
    proxy: node ? { '/api': node } : undefined,
  },
  // The pages run in the webview of the system, and in any current browser.
  // Their content security policy takes files alone, so none is inlined.
  build: { target: 'es2022', assetsInlineLimit: 0 },
  test: { environment: 'jsdom' },
});
