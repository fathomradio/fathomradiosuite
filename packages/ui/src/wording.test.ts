// SPDX-License-Identifier: GPL-2.0-or-later
import assert from "node:assert/strict"
import { readdirSync, readFileSync } from "node:fs"
import { test } from "node:test"

import { visibleText, wordingProblems } from "./wording.ts"

test("text is taken from quotes and from between tags, not from comments or code", () => {
  const found = visibleText('// the colour\nconst favourites = "grey"\n<p title="Pick a colour">The centre {n} of it</p>')
  assert.deepEqual(found, ["Pick a colour", "The centre"])
})

test("ruled-out wording is named with what to write", () => {
  assert.equal(wordingProblems('"Your favourite band"').length, 1)
  assert.deepEqual(wordingProblems('"Your favorite band"'), [])
})

test("the shared packages keep to the guide", () => {
  for (const folder of ["../../ui/src/", "../../theme/src/", "../../map/src/", "../../waterfall/src/"]) {
    const at = new URL(folder, import.meta.url)
    for (const file of readdirSync(at, { recursive: true }) as string[]) {
      if (!/\.tsx?$/.test(file) || /test\.|wording|-data\./.test(file)) continue
      assert.deepEqual(wordingProblems(readFileSync(new URL(file, at), "utf8")), [], file)
    }
  }
})
