import tailwind from "@tailwindcss/vite"
import react from "@vitejs/plugin-react"
import { defineConfig, type Plugin } from "vite"

// The built page may load only its own files, so it cannot send the
// recording anywhere. The threads are built into the page and started from
// blobs, because those keep this policy; a worker with a file of its own
// would not have it.
const policy: Plugin = {
  name: "content-policy",
  apply: "build",
  transformIndexHtml: () => [{
    tag: "meta",
    attrs: {
      "http-equiv": "Content-Security-Policy",
      content: "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; worker-src blob:; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self' data:; form-action 'none'; base-uri 'none'",
    },
    injectTo: "head-prepend",
  }],
}

// Both servers bind loopback only, on the SDR app's own port next to the
// other apps' in the shared UI spec.
export default defineConfig({
  root: "web",
  base: "./",
  plugins: [react(), tailwind(), policy],
  build: { outDir: "../dist", emptyOutDir: true },
  server: { host: "127.0.0.1", port: 43122, strictPort: true, fs: { allow: [".."] } },
  preview: { host: "127.0.0.1", port: 43122, strictPort: true },
})
