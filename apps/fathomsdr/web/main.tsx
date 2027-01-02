import "@fathom/ui"

import { StrictMode } from "react"
import { createRoot } from "react-dom/client"
import { applyTheme } from "@fathom/theme"
import { App } from "./App.tsx"
import { keptTheme } from "./Help.tsx"
import wasm from "./pkg/fathomsdr_web_bg.wasm?url"

applyTheme(keptTheme())
const root = createRoot(document.getElementById("root")!)
const load = async () => {
  const got = await fetch(wasm)
  if (!got.ok) throw Error(`${got.status} ${got.statusText}`)
  // Compiled once, for every thread.
  return WebAssembly.compile(await got.arrayBuffer())
}
load().then(
  module => root.render(<StrictMode><App module={module} /></StrictMode>),
  (e: unknown) => root.render(<p role="alert" className="p-4">Could not start the receiver: {String(e)}</p>),
)
