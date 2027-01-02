import "@fathom/ui"

import { StrictMode } from "react"
import { createRoot } from "react-dom/client"

import { connect, practiceSeed, profileFields } from "./api.ts"

async function start() {
  let backend = await connect()
  const seed = await practiceSeed()
  if (seed) {
    const { memoryStore, practiceBackend } = await import("./practice-desk.ts")
    // Before the page reads what the usual window keeps.
    Object.defineProperty(window, "localStorage", { value: memoryStore(seed.kept) })
    if (seed.profile) await backend.saveProfile(profileFields(seed.profile))
    backend = practiceBackend(backend, seed)
  }
  const { App } = await import("./App.tsx")
  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <App backend={backend} />
    </StrictMode>,
  )
}
void start()
