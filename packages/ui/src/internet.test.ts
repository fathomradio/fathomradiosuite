// SPDX-License-Identifier: GPL-2.0-or-later
import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { test } from "node:test"
import { INTERNET, internetUse } from "./internet.ts"

test("the list in the apps is the one in the documentation", () => {
  const page = readFileSync(new URL("../../../docs/internet.md", import.meta.url), "utf8")
  const rows = page
    .split("\n")
    .filter((line) => line.startsWith("| Fathom"))
    .map((line) => line.split("|").slice(1, -1).map((cell) => cell.trim()))
    .map(([app, feature, asks, tells]) => ({ app: app!.split(",")[0], feature, asks, tells }))
  assert.deepEqual(rows, [...INTERNET])
})

test("an app gets only its own", () => {
  assert.equal(internetUse("FathomCW").length, 2)
  assert.deepEqual(internetUse("FathomSDR"), [])
})
