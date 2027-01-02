import assert from "node:assert/strict"
import test from "node:test"
import { dialDigits, parseDialKhz, setDigit, stepDigit } from "./src/dial-input.ts"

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

test("the digit readout shows MHz down to Hz and steps one place at a time", () => {
  const digits = dialDigits(7_030_500)
  assert.deepEqual(digits.map((d) => d.digit).join(""), "7030500")
  assert.equal(digits[0].place, 1e6)
  assert.deepEqual(dialDigits(14_025_000).map((d) => d.digit).join(""), "14025000")
  assert.equal(stepDigit(7_030_500, 1000, 1), 7_031_500)
  // Stepping carries: 7.039 + 1 kHz digit at 9 becomes 7.040.
  assert.equal(stepDigit(7_039_000, 1000, 1), 7_040_000)
  assert.equal(stepDigit(500, 1000, -1), 0)
  assert.equal(setDigit(7_030_500, 100, 9), 7_030_900)
  assert.equal(setDigit(7_030_500, 1e6, 1), 1_030_500)
})
