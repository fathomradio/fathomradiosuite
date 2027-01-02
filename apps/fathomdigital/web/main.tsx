import "@fathom/ui"

import { StrictMode } from "react"
import { createRoot } from "react-dom/client"

import { connect } from "./api.ts"
import { App } from "./App.tsx"

connect().then((backend) => {
  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <App backend={backend} />
    </StrictMode>,
  )
})
