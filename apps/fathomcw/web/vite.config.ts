import tailwindcss from "@tailwindcss/vite"
import react from "@vitejs/plugin-react"
import { defineConfig } from "vite"

export default defineConfig({
  build: { assetsInlineLimit: 0 },
  plugins: [react(), tailwindcss()],
  // Resolve the linked @fathom packages through node_modules, so their
  // imports use this app's React and Tailwind helpers.
  resolve: { preserveSymlinks: true },
  server: { host: "127.0.0.1", port: 43117, strictPort: true },
  preview: { host: "127.0.0.1", port: 43117, strictPort: true },
})
