import tailwindcss from "@tailwindcss/vite"
import react from "@vitejs/plugin-react"
import { defineConfig } from "vite"

import { licenses } from "../../../scripts/licenses/licenses.ts"

export default defineConfig({
  build: {
    assetsInlineLimit: 0,
    rolldownOptions: {
      output: {
        // Dependencies in their own chunks, so the app's chunk stays under
        // Vite's 500 kB warning. All of them still load at startup.
        codeSplitting: {
          groups: [
            { name: "react", test: /[\\/]node_modules[\\/](react|react-dom|scheduler)[\\/]/ },
            { name: "vendor", test: /[\\/]node_modules[\\/]/ },
          ],
        },
      },
    },
  },
  plugins: [
    react(),
    tailwindcss(),
    licenses([
      { manifest: "../src-tauri/Cargo.toml", crate: "fathom-desktop" },
      { manifest: "../../../Cargo.toml", crate: "fathom-wasm", target: "wasm32-unknown-unknown" },
    ]),
  ],
  // Resolve the linked @fathom packages through node_modules, so their
  // imports use this app's React and Tailwind helpers.
  resolve: { preserveSymlinks: true },
  server: { host: "127.0.0.1", port: 43117, strictPort: true },
  preview: { host: "127.0.0.1", port: 43117, strictPort: true },
})
