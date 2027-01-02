import tailwind from "@tailwindcss/vite"
import react from "@vitejs/plugin-react"
import { defineConfig } from "vite"

import { licenses } from "../../../scripts/licenses/licenses.ts"

// The page the window loads. The dev server binds loopback only, on the
// digital app's own port from the shared UI spec.
export default defineConfig({
  root: "web",
  plugins: [react(), tailwind(), licenses([{ manifest: "src-tauri/Cargo.toml", crate: "fathomdigital-desktop" }])],
  build: { outDir: "../dist", emptyOutDir: true },
  server: { host: "127.0.0.1", port: 43118, strictPort: true },
  preview: { host: "127.0.0.1", port: 43118, strictPort: true },
})
