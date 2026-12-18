import tailwind from "@tailwindcss/vite"
import { defineConfig } from "vite"

export default defineConfig({
  plugins: [tailwind()],
  build: {
    lib: { entry: "web/index.tsx", formats: ["es"] },
    rollupOptions: { external: ["react", "react/jsx-runtime", "react-dom"] },
  },
})
