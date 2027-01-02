import assert from "node:assert/strict"
import { test } from "node:test"

import { batteryNow, batteryText, fieldGap, huntable, NO_BATTERY, readBattery, readFieldMode, typedNumber, withReading, type Battery } from "./fieldmode.ts"

const T = Date.parse("2026-12-17T12:00:00Z")
const MIN = 60_000

test("a mode asks for the reference it needs", () => {
  const line = { call: "k1abc", theirRef: "", myRef: "" }
  assert.equal(fieldGap("", line), null)
  assert.equal(fieldGap("activate", line)?.field, "myRef")
  assert.equal(fieldGap("activate", { ...line, myRef: "US-9998" }), null)
  assert.match(fieldGap("hunt", line)!.text, /K1ABC/)
  assert.equal(fieldGap("hunt", { ...line, theirRef: "US-9998" }), null)
  assert.equal(fieldGap("hunt", { ...line, theirRef: "US-9998", myRef: "US-9999" })?.field, "myRef")
  assert.deepEqual([readFieldMode({ getItem: () => "hunt" }), readFieldMode({ getItem: () => "x" })], ["hunt", ""])
})

test("hunting leaves out what was worked today", () => {
  const at = (status: "new" | "before" | "today" | "unknown") => ({ program: "POTA" as const, reference: "US-9998", name: null, status })
  assert.equal(huntable({ dupe: false, activations: [] }), false)
  assert.equal(huntable({ dupe: false, activations: [at("today")] }), false)
  assert.equal(huntable({ dupe: false, activations: [at("today"), at("before")] }), true)
  assert.equal(huntable({ dupe: false, activations: [at("unknown")] }), true)
  assert.equal(huntable({ dupe: true, activations: [at("new")] }), false)
})

test("two readings give the time left, and one needs the typed numbers", () => {
  let b: Battery = withReading(NO_BATTERY, 90, T)
  assert.deepEqual(batteryNow(b, T), { percent: 90, leftMs: null, from: null })
  assert.equal(batteryText(b, T), "Battery 90% at 12:00")
  // 10 Ah at 1 A is 10 % an hour.
  const typed = batteryNow({ ...b, capacity: 10, amps: 1 }, T + 60 * MIN)!
  assert.deepEqual([Math.round(typed.percent), Math.round(typed.leftMs! / MIN), typed.from], [80, 480, "typed"])
  b = withReading({ ...b, capacity: 10, amps: 1 }, 70, T + 60 * MIN)
  assert.equal(batteryText(b, T + 60 * MIN), "Battery about 70%, 3 h 30 min left at the use so far")
  assert.match(batteryText(b, T + 600 * MIN), /about 0%, 0 min/)
  // Charged or changed.
  assert.equal(withReading(b, 100, T + 90 * MIN).readings.length, 1)
  // Too soon to tell.
  assert.equal(batteryNow(withReading(withReading(NO_BATTERY, 90, T), 89, T + 5 * MIN), T + 5 * MIN)!.leftMs, null)
  assert.equal(batteryText(NO_BATTERY, T), "Battery")
})

test("kept readings are checked, and yesterday's are dropped", () => {
  const kept = JSON.stringify({ readings: [{ at: T - 25 * 60 * MIN, percent: 90 }, { at: T - MIN, percent: 80 }, { at: T - MIN, percent: 180 }, null], capacity: -1, amps: 2 })
  assert.deepEqual(readBattery({ getItem: () => kept }, T), { readings: [{ at: T - MIN, percent: 80 }], capacity: null, amps: 2 })
  assert.deepEqual(readBattery({ getItem: () => "{" }, T), NO_BATTERY)
  assert.deepEqual([typedNumber("1,5"), typedNumber("80 %"), typedNumber("x"), typedNumber("")], [1.5, 80, null, null])
})
