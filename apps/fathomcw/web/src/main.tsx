import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
// The suite's shared theme (tokens, fonts and the System, Deep, Night and
// Daylight themes) and controls. Its stylesheet is this app's one Tailwind
// entry and also scans this app's sources. The desktop app overrides the
// System tokens with the desktop theme's palette when it can read one (see
// system-theme.ts).
import "@fathom/ui"
import "./tones.css"
import App from "./App.tsx"

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
)
