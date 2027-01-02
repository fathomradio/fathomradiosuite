import assert from "node:assert/strict"
import { test } from "node:test"

import type { Outing } from "./api.ts"
import { ownRefs, pace, places, progressLine, readGoal, records, typedGoal, underway } from "./outings.ts"

const NOON = Date.parse("2026-12-17T12:00:00Z")
const MIN = 60_000
const at = (reference: string, date: string, more: Partial<Outing> = {}): Outing => ({
  date, reference, call: "N0CALL", name: null, summit: reference.includes("/"), contacts: 0, counted: 0, stations: 0, both: 0, bands: [], modes: [], first: "1200", last: "1200", bestHour: 0, timesMs: [], ...more,
})
const none = { park: null, summit: null }

test("only today's activation under the own call is under way", () => {
  const all = [at("US-9998", "2026-12-17"), at("US-9998", "2026-12-16"), at("US-9999", "2026-12-17", { call: "N0CALL/P" })]
  const now = underway(all, "us-9998, US-9999,US-9998", "n0call", NOON)
  assert.deepEqual(now.map((n) => [n.reference, n.outing?.date]), [["US-9998", "2026-12-17"], ["US-9999", undefined]])
  // Midnight UTC starts over.
  assert.equal(underway(all, "US-9998", "N0CALL", NOON + 720 * MIN)[0].outing, null)
  assert.deepEqual(ownRefs(""), [])
})

test("the pace waits for ten minutes and looks back one hour", () => {
  const some = (...ago: number[]) => at("US-9998", "2026-12-17", { timesMs: ago.map((m) => NOON - m * MIN), counted: ago.length })
  assert.equal(pace(some(9, 1), NOON), null)
  assert.equal(pace(some(30, 20, 10), NOON), 6)
  assert.equal(pace(some(200, 190, 10), NOON), 1)
  assert.equal(pace(some(), NOON), null)
})

test("progress says what is left, and what does not fit in the day", () => {
  const o = at("US-9998", "2026-12-17", { counted: 3, both: 1, timesMs: [30, 20, 10].map((m) => NOON - m * MIN) })
  assert.equal(progressLine("US-9998", null, none, NOON), "US-9998: 0 contacts today")
  assert.equal(progressLine("US-9998", o, { park: 9, summit: 1 }, NOON), "US-9998: 3 of 9 contacts today · 6 an hour · about 1 h 0 min to go · 1 park to park")
  assert.match(progressLine("US-9998", o, { park: 3, summit: null }, NOON), /goal reached/)
  assert.match(progressLine("US-9998", o, { park: 900, summit: null }, NOON), /not before the UTC day ends/)
  assert.match(progressLine("US-9998", null, none, NOON + 690 * MIN), /the UTC day ends in 30 min/)
})

test("places count days, and the first of equals keeps a record", () => {
  const all = [at("US-9998", "2026-12-18", { counted: 5 }), at("US-9998", "2026-12-17", { counted: 5 }), at("US-9998", "2026-12-17", { call: "N0CALL/P", counted: 1 }), at("US-9997", "2026-12-16", { counted: 2 })]
  assert.deepEqual(places(all).map((p) => [p.reference, p.days, p.contacts, p.last]), [["US-9998", 2, 11, "2026-12-18"], ["US-9997", 1, 2, "2026-12-16"]])
  assert.deepEqual(records(all).map((r) => [r.what, r.value, r.outing.date]), [["Most contacts", 5, "2026-12-17"]])
})

test("a goal is a whole number or none", () => {
  assert.deepEqual([typedGoal("10"), typedGoal(""), typedGoal("0"), typedGoal("4.5")], [10, null, null, null])
  assert.deepEqual(readGoal({ getItem: () => '{"park":10,"summit":"x"}' }), { park: 10, summit: null })
  assert.deepEqual(readGoal({ getItem: () => "{" }), none)
})
