import assert from "node:assert/strict"
import { readdirSync, readFileSync } from "node:fs"
import { test } from "node:test"

// The map asks nobody for anything: no request is made, and no address is
// kept, in what the apps bundle.
test("the package has no way to the network", () => {
  const files = readdirSync(new URL(".", import.meta.url)).filter((f) => /\.(ts|tsx|css)$/.test(f) && !f.includes(".test."))
  assert.ok(files.length > 15)
  for (const file of files) {
    const text = readFileSync(new URL(file, import.meta.url), "utf8")
    // The name of a drawing format is not an address anyone visits.
    const code = text.replaceAll("http://www.w3.org/2000/svg", "").replace(/\/\*[\s\S]*?\*\/|^\s*\/\/.*$/gm, "")
    assert.doesNotMatch(code, /\bfetch\s*\(|XMLHttpRequest|WebSocket|EventSource|sendBeacon|importScripts|https?:\/\/|url\(\s*["']?\/\//, file)
  }
})
