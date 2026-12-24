import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { test } from "node:test"

import { articles } from "@fathom/ui/manual"

test("the manual inside the app reads all of the README", () => {
  const all = articles(readFileSync(new URL("../README.md", import.meta.url), "utf8").replace(/^### /gm, "## "))
  assert.ok(all.length > 10)
  assert.equal(new Set(all.map((a) => a.id)).size, all.length)
  for (const a of all) {
    // Nothing of the markup is left over.
    const said = a.blocks.flatMap((b) => ("text" in b ? (Array.isArray(b.text) ? b.text : []) : b.kind === "list" ? b.items.flatMap((i) => i.text) : [b.head, ...b.rows].flat(2)))
    for (const s of said) if (s.kind !== "code") assert.doesNotMatch(s.text, /\*\*|`|\]\(|^#/, `${a.title}: ${s.text}`)
  }
})
