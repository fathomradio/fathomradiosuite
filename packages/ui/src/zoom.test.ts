// SPDX-License-Identifier: GPL-2.0-or-later
import assert from "node:assert/strict"
import { test } from "node:test"
import { readZoom, stepZoom, zoomKey } from "./zoom.ts"

test("sizes go step by step and stop at the ends", () => {
  assert.equal(stepZoom(100, 1), 110)
  assert.equal(stepZoom(100, -1), 90)
  assert.equal(stepZoom(200, 1), 200)
  assert.equal(stepZoom(50, -1), 50)
})

test("only a known size is taken back", () => {
  assert.equal(readZoom("125"), 125)
  for (const bad of [null, "", "0", "1000", "NaN", "101"]) assert.equal(readZoom(bad), 100)
})

test("the keys are those of a browser, and typing is left alone", () => {
  const key = (key: string, held = {}) => zoomKey({ key, ctrlKey: false, metaKey: false, altKey: false, ...held })
  assert.equal(key("=", { ctrlKey: true }), 1)
  assert.equal(key("-", { metaKey: true }), -1)
  assert.equal(key("0", { ctrlKey: true }), 0)
  assert.equal(key("0"), null)
  assert.equal(key("-", { ctrlKey: true, altKey: true }), null)
  assert.equal(key("a", { ctrlKey: true }), null)
})
