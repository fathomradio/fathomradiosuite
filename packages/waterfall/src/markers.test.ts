import assert from "node:assert/strict"
import { test } from "node:test"

import { labelText, markerWords, originOf, originLine, placeMarkers, readMarkers, referenceOf, standingMark, type BandMarker } from "./markers.ts"

const at = (call: string, khz: number, more: Partial<BandMarker> = {}): BandMarker => ({ call, freq_hz: khz * 1000, heard_ms: 0, sources: ["cluster"], ...more })
const view = (hz: number) => (hz - 14_000_000) / 100_000

test("only markers that can be drawn are read", () => {
  assert.deepEqual(readMarkers(null), [])
  assert.deepEqual(readMarkers({ markers: "x" }), [])
  const good = at("K1ABC", 14_025)
  assert.deepEqual(readMarkers({ markers: [good, { ...good, freq_hz: 0 }, { ...good, sources: [1] }, null] }), [good])
})

test("a station heard here is told from one that others reported", () => {
  assert.deepEqual([["suite"], ["suite", "rbn"], ["rbn"]].map((sources) => originOf({ sources })), ["here", "both", "outside"])
  assert.deepEqual([originLine("here"), originLine("outside")], ["solid", "dashed"])
})

test("the words say why it is marked and who heard it", () => {
  const m = at("K1ABC", 14_025, { mode: "CW", note: "new park, US-9998", standing: "new", sources: ["suite", "pota"] })
  assert.equal(markerWords(m, 180_000), "K1ABC 14025.0 kHz CW · new park, US-9998 · heard here and reported: this station, POTA · 3 min ago")
  assert.match(markerWords(at("K1ABD", 14_025, { standing: "dupe" }), 0), /worked before .* just now/)
  assert.deepEqual([standingMark(m), standingMark({ standing: "needed" }), standingMark({ standing: "later" })], ["★ ", "• ", ""])
})

test("the ones that matter get the room", () => {
  const same = [at("K1ABC", 14_050), at("K1ABD", 14_050, { standing: "new" }), at("K1AMXT", 14_050, { standing: "dupe" }), at("W1AMXY", 14_090), at("W1AMXT", 14_200)]
  const { placed, hidden } = placeMarkers(same, view, 1000, 2)
  assert.equal(hidden, 1)
  assert.deepEqual(placed.map((p) => [p.marker.call, p.row]), [["K1ABD", 0], ["K1ABC", 1], ["W1AMXY", 0]])
  assert.deepEqual(placeMarkers(same, () => null, 1000), { placed: [], hidden: 0 })
})

test("a park or a summit stands behind the call", () => {
  assert.equal(labelText(at("K1ABC", 14_025, { standing: "new", note: "new park, watched: DX, US-9998, US-9999" })), "★ K1ABC US-9998")
  assert.equal(labelText(at("K1ABC", 14_025, { note: "W1/AA-001" })), "K1ABC W1/AA-001")
  for (const note of ["new grid FN31 on 20M", "zone 5", "2026-12-25", ""]) assert.equal(referenceOf({ note }), "", note)
})
