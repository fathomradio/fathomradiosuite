import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import { licenses } from './scripts/licenses.mjs'

export default defineConfig({
  plugins: [react(), licenses()],
  build: { assetsInlineLimit: 0, sourcemap: false },
})
