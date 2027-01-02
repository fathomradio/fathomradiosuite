import assert from "node:assert/strict"
import { test } from "node:test"
import { DEFAULT_LINES, mapItems, parseLines, times } from "./lines.ts"
import type { Pass, Position } from "./passes.ts"

const pass: Pass = {
  satellite: 25544, name: "ISS (ZARYA)", start: 1000, upAtStart: false, startAzimuth: 222, end: 1600, upAtEnd: false,
  endAzimuth: 59, peak: 1300, peakAzimuth: 140, peakElevation: 49, peakLat: 38, peakLon: -70, footprintKm: 2200,
  sky: [[1000, 222, 0], [1300, 140, 49], [1600, 59, 0]], track: [[20, -90], [38, -70], [50, -40]], byEye: [],
}
const at = (over: Partial<Position> = {}): Position => ({ utc: 1250, azimuth: 1, elevation: 2, rangeKm: 3, rangeRateKmS: 4, altitudeKm: 5, lat: 6, lon: 7, footprintKm: 800, speedKmS: 9, heading: 10, groundKm: 11, sunlight: "full", sunElevation: 12, ...over })
const items = (over: Partial<Parameters<typeof mapItems>[0]> = {}) =>
  new Map(mapItems({ satellites: [], circled: new Set(), pass: undefined, track: [], windows: [], partners: [], lines: DEFAULT_LINES, now: 1250, local: false, ...over }).map(i => [i.sourceId, i]))

test("satellites carry their name, and coverage only where asked for", () => {
  const found = items({ satellites: [{ id: 1, name: "A", at: at() }, { id: 2, name: "B", at: at({ sunlight: "eclipse" }) }, { id: 3, name: "C", at: at({ sunlight: "partial" }) }], circled: new Set([2]) })
  assert.deepEqual([...found.values()].map(i => [i.text, i.footprintKm]), [["A", undefined], ["B", 800], ["C", undefined]])
  assert.deepEqual([...found.values()].map(i => i.label), ["A", "B, in the Earth's shadow", "C, partly shaded"])
  assert.ok([...found.values()].every(i => i.predicted && i.layer === "satellite"))
})

test("the track parts at the satellite and has a time every ten minutes", () => {
  const track = times(600, 1860, 60).map(utc => ({ utc, lat: utc / 100, lon: 0 }))
  const found = items({ track: [...track.filter(p => p.utc < 1250), { utc: 1250, lat: 12.5, lon: 0 }, ...track.filter(p => p.utc > 1250)] })
  const past = found.get("past")!
  const ahead = found.get("ahead")!
  assert.deepEqual([past.path!.at(-1), ahead.path![0]], [{ lat: 12.5, lon: 0 }, { lat: 12.5, lon: 0 }])
  assert.deepEqual([past.style!.dash, ahead.style!.dash, ahead.style!.arrow], ["dotted", "dashed", true])
  // A line has no place of its own, so it gets no marker.
  assert.equal(past.position, undefined)
  const marks = [...found.values()].filter(i => i.sourceId.startsWith("mark:"))
  assert.deepEqual(marks.map(m => [m.text, m.position!.lat]), [["00:10", 6], ["00:20", 12], ["00:30", 18]])
  assert.deepEqual(marks.map(m => m.style!.color), ["var(--color-muted)", "var(--color-muted)", "var(--color-foam)"])
  assert.equal(items({ track: [track[0]!] }).has("past"), false)
})

test("shared times are drawn over the pass and named", () => {
  const with_ = { call: "K1ABC", start: 1100, end: 1200, partnerPeak: 30 }
  const found = items({ pass, windows: [{ with: with_, track: times(1100, 1200, 50).map(utc => ({ utc, lat: utc / 100, lon: -70 })) }], partners: [{ call: "K1ABC", grid: "FN31" }] })
  assert.equal(found.get("pass")!.path!.length, 3)
  assert.equal(found.get("shared:K1ABC:1100")!.path!.length, 3)
  const mark = found.get("sharedmark:K1ABC:1100")!
  assert.deepEqual([mark.text, mark.label, mark.position], ["K1ABC 00:18", "Shared with K1ABC from 00:18 to 00:20", { lat: 11.5, lon: -70 }])
  const partner = found.get("partner:K1ABC")!
  assert.ok(partner.layer === "partners" && partner.locator === "FN31" && !partner.predicted)
})

test("times hold both ends", () => {
  assert.deepEqual(times(0, 25, 10), [0, 10, 20, 25])
  assert.deepEqual(times(5, 5, 10), [5])
})

test("stored looks fall back one by one", () => {
  for (const bad of [undefined, null, 3, [], { pass: null }]) assert.deepEqual(parseLines(bad), DEFAULT_LINES)
  const mine = { ...DEFAULT_LINES, pass: { color: "ink", dash: "dotted", width: 4, opacity: 0 } }
  assert.deepEqual(parseLines(JSON.parse(JSON.stringify(mine))), mine)
  assert.deepEqual(parseLines({ pass: { color: "url(x)", dash: "wavy", width: 99, opacity: 0.5 } }).pass, { ...DEFAULT_LINES.pass, opacity: 0.5 })
})
