import assert from "node:assert/strict"
import { test } from "node:test"

import { bandShown, EVERYTHING, filterText, passes, readFilter, saveFilter, withMode, youngEnough } from "./mapfilter.ts"

test("the filter comes back, and anything odd is everything", () => {
  const kept = new Map<string, string>()
  const store = { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v) }
  assert.deepEqual(readFilter(store), EVERYTHING)
  const own = { band: "radio", modes: ["CW", "Digital"], days: 7 } as const
  saveFilter({ ...own, modes: [...own.modes] }, store)
  assert.deepEqual(readFilter(store), own)
  for (const odd of ["{", "7", '{"band":"11M","modes":["AM",3],"days":2}', '{"band":"toString","modes":["Phone","CW","Digital"]}']) {
    assert.deepEqual(readFilter({ getItem: () => odd }), EVERYTHING, odd)
  }
})

test("modes are mixed, and all of them is no filter", () => {
  const cw = withMode(EVERYTHING, "CW")
  assert.deepEqual(cw.modes, ["CW"])
  const two = withMode(cw, "Phone")
  assert.deepEqual([two.modes, withMode(two, "CW").modes, withMode(two, "Digital").modes], [["CW", "Phone"], ["Phone"], []])
})

test("contacts, spots and reports pass by the same rule", () => {
  const ft8 = { band: "20M", mode: "FT8" }
  assert.ok(passes([], "", ft8) && passes(["Digital"], "20M", ft8) && passes(["CW", "Digital"], "", ft8))
  assert.ok(!passes(["CW"], "", ft8) && !passes([], "40M", ft8))
  assert.ok(!passes(["CW"], "", { band: "20M", mode: "" }), "an unknown mode is not claimed to be CW")
  const now = Date.parse("2026-12-24T12:00:00Z")
  const row = { date: "2026-12-23", time: "115900" }
  assert.deepEqual([0, 1, 7].map((days) => youngEnough(days, row, now)), [true, false, true])
})

test("the radio's band is followed, and said when it is not known", () => {
  const radio = { band: "radio", modes: ["CW" as const], days: 1 }
  assert.deepEqual([bandShown(radio, "40M"), bandShown(radio, null), bandShown(EVERYTHING, "40M")], ["40M", "", ""])
  assert.equal(filterText(radio, "40M"), "Only 40M, CW, contacts of the last 24 hours")
  assert.equal(filterText(radio, null), "The radio's band is not known, so every band is shown. Only CW, contacts of the last 24 hours")
  assert.equal(filterText(EVERYTHING, null), "")
})
