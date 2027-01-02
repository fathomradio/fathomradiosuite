import tailwind from "@tailwindcss/vite"
import react from "@vitejs/plugin-react"
import { defineConfig, type Plugin } from "vite"

// The built page may load only its own files, so it cannot send the
// station's location or the elements anywhere.
const policy: Plugin = {
  name: "content-policy",
  apply: "build",
  transformIndexHtml: () => [{
    tag: "meta",
    attrs: {
      "http-equiv": "Content-Security-Policy",
      content: "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self' data:; form-action 'none'; base-uri 'none'",
    },
    injectTo: "head-prepend",
  }],
}

// Both servers bind loopback only, on Satellite's own port next to the
// other apps' in the shared UI spec.
export default defineConfig({
  root: "web",
  base: "./",
  plugins: [react(), tailwind(), policy],
  build: { outDir: "../dist", emptyOutDir: true },
  server: { host: "127.0.0.1", port: 43121, strictPort: true, fs: { allow: [".."] } },
  preview: { host: "127.0.0.1", port: 43121, strictPort: true },
})
