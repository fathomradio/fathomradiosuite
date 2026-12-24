import "@fathom/ui"

import { StrictMode } from "react"
import { createRoot } from "react-dom/client"
import { applyTheme } from "@fathom/theme"
import { App } from "./App.tsx"
import { keptTheme } from "./Help.tsx"
import init from "./pkg/fathomsdr_web.js"

applyTheme(keptTheme())
const root = createRoot(document.getElementById("root")!)
init().then(
  () => root.render(<StrictMode><App /></StrictMode>),
  (e: unknown) => root.render(<p role="alert" className="p-4">Could not start the receiver: {String(e)}</p>),
)
