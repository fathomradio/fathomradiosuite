import assert from "node:assert/strict"
import { readdirSync, readFileSync } from "node:fs"
import { test } from "node:test"
import { wordingProblems } from "@fathom/ui/wording"

test("the screens keep to the interface guide", () => {
  const at = new URL("./", import.meta.url)
  for (const file of readdirSync(at)) {
    if (!/\.tsx?$/.test(file) || file.includes(".test.")) continue
    assert.deepEqual(wordingProblems(readFileSync(new URL(file, at), "utf8")), [], file)
  }
})
