import assert from "node:assert/strict"
import test from "node:test"

import { sizeText, updateText, type UpdateView } from "./updates.ts"

const view: UpdateView = { on: true, test: false, current: "1.2.0", newer: null, older: [], checked_ms: null, problem: null }
const newer = { version: "1.3.0", test: false, page: "", published: "", notes: "", files: [] }

test("the line says what is known, and no more", () => {
  assert.equal(updateText(view), "This is version 1.2.0.")
  assert.equal(updateText({ ...view, checked_ms: 1 }), "This is version 1.2.0. There is no newer one.")
  assert.equal(updateText({ ...view, checked_ms: 1, newer }), "This is version 1.2.0. 1.3.0 is out.")
  assert.equal(updateText({ ...view, newer: { ...newer, test: true } }), "This is version 1.2.0. 1.3.0, made for testing, is out.")
  assert.equal(updateText({ ...view, checked_ms: 1, problem: "No network." }), "This is version 1.2.0. No network.")
})

test("sizes are short", () => {
  assert.equal(sizeText(10), "1 kB")
  assert.equal(sizeText(1_834_620), "1.8 MB")
})
