import assert from "node:assert/strict"
import test from "node:test"

import { radioOptions, type RadioReport } from "./radios.ts"

const main: RadioReport = { name: "Main", state: "receives", freq_hz: 14_025_000, mode: "CW" }
const second: RadioReport = { name: "Second", state: "off", freq_hz: 7_030_000 }
const of = (chosen: string | null, ...radios: RadioReport[]) => radioOptions({ chosen, radios, problem: null })

test("one radio is no choice", () => {
  assert.deepEqual(radioOptions(null), [])
  assert.deepEqual(of(null), [])
  assert.deepEqual(of(null, main), [])
})

test("each radio is offered with its dial, and only while it runs", () => {
  assert.deepEqual(of(null, main, second), [
    { value: "", text: "The usual station", off: false },
    { value: "Main", text: "Main, 14.025 MHz CW", off: false },
    { value: "Second", text: "Second, not running", off: true },
  ])
})

test("a chosen radio that is gone stays in the list", () => {
  assert.deepEqual(of("Portable", main).at(-1), { value: "Portable", text: "Portable, not running", off: true })
  assert.equal(of("Portable").length, 2)
})
