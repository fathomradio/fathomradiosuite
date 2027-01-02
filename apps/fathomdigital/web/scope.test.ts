import assert from "node:assert/strict"
import { test } from "node:test"

import { USUAL } from "./plan.ts"
import { clickAt, hoverText, marksOf, noiseOf, outside, scopeColumns, scopeTicks, viewOf } from "./scope.ts"

const line = { center_hz: 14_100_000, width_hz: 200_000 }

test("a narrow view is around the dial and never past what is heard", () => {
  assert.deepEqual(viewOf(line, 0, 14_074_000), { lowHz: 14_000_000, highHz: 14_200_000 })
  assert.deepEqual(viewOf(line, 50_000, 14_074_000), { lowHz: 14_049_000, highHz: 14_099_000 })
  assert.deepEqual(viewOf(line, 50_000, 14_005_000), { lowHz: 14_000_000, highHz: 14_050_000 })
  assert.deepEqual(viewOf(line, 50_000, 7_074_000), { lowHz: 14_075_000, highHz: 14_125_000 })
  assert.deepEqual(viewOf({ ...line, center_hz: null }, 0, 14_074_000), { lowHz: -100_000, highHz: 100_000 })
})

test("a signal is drawn where it is, and nothing where nothing was heard", () => {
  const levels = new Uint8Array(400).fill(10)
  levels[148] = 200
  // 148 bins of 500 Hz above 14.000 MHz.
  const at = scopeColumns(levels, line, { lowHz: 14_050_000, highHz: 14_100_000 }, 100)
  assert.equal(at.indexOf(200), 48)
  const wide = scopeColumns(levels, line, { lowHz: 13_900_000, highHz: 14_100_000 }, 100)
  assert.deepEqual([wide[10], wide.indexOf(200)], [0, 87])
  assert.equal(noiseOf(levels), 10)
})

test("the parts in no amateur band are told", () => {
  assert.deepEqual(outside({ lowHz: 13_950_000, highHz: 14_400_000 }), [{ lowHz: 13_950_000, highHz: 14_000_000 }, { lowHz: 14_350_000, highHz: 14_400_000 }])
  assert.deepEqual(outside({ lowHz: 14_050_000, highHz: 14_100_000 }), [])
  assert.equal(outside({ lowHz: 9_000_000, highHz: 9_100_000 }).length, 1)
})

test("a click goes to a mode's frequency on its shading, and else brings the signal to the chosen place", () => {
  const view = viewOf(line, 0, null)
  const all = marksOf(USUAL, "", null, view)
  assert.deepEqual([...new Set(all.map((m) => m.name))].sort(), ["FT4", "FT8", "JS8", "PSK", "RTTY", "WSPR"])
  const ft8 = marksOf(USUAL, "", "ft8", view)
  assert.deepEqual(clickAt(14_075_200, ft8, 1, 1500), { hz: 14_074_000, rig: "USB" })
  assert.deepEqual(clickAt(14_030_000, ft8, 1, 1500), { hz: 14_028_500, rig: null })
  assert.deepEqual(clickAt(14_030_000, ft8, -1, 1500), { hz: 14_031_500, rig: null })
  assert.deepEqual(clickAt(14_030_000, ft8, null, 1500), { hz: 14_030_000, rig: null })
  assert.equal(hoverText(14_075_200, 155, ft8, 14_074_000), "14 075.20 kHz · 20m · FT8 · -50 dB · a click tunes to 14.074.000")
  assert.match(hoverText(13_990_000, 155, ft8, null), /no amateur band · -50 dB$/)
})

test("the scale has round marks", () => {
  assert.deepEqual(scopeTicks({ lowHz: 14_000_100, highHz: 14_200_000 }, 1000).slice(0, 2), [{ hz: 14_020_000, text: "14 020" }, { hz: 14_040_000, text: "14 040" }])
})
