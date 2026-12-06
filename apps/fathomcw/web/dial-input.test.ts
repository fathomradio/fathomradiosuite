import assert from "node:assert/strict"
import test from "node:test"
import { parseDialKhz } from "./src/dial-input.ts"

test("a typed dial keeps its decimal and accepts MHz", () => {
  assert.equal(parseDialKhz("7030.5"), 7030.5)
  assert.equal(parseDialKhz("7030,5"), 7030.5)
  assert.equal(parseDialKhz("7025"), 7025)
  assert.equal(parseDialKhz("14.025"), 14025)
  assert.equal(parseDialKhz("7.025"), 7025)
  assert.equal(parseDialKhz(" 1810 "), 1810)
  assert.equal(parseDialKhz("136"), 136)
})

test("half-typed text is not a frequency yet", () => {
  for (const text of ["", "7030.", ".", "-7", "abc", "0"]) assert.equal(parseDialKhz(text), null, text)
})
