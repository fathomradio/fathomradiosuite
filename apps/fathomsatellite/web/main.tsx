import "@fathom/ui"

import { StrictMode } from "react"
import { createRoot } from "react-dom/client"
import { App } from "./App.tsx"
import { init } from "./search.ts"

const root = createRoot(document.getElementById("root")!)
init().then(
  () => root.render(<StrictMode><App /></StrictMode>),
  (e: unknown) => root.render(<p role="alert" className="p-4">Could not start the pass predictions: {String(e)}</p>),
)
