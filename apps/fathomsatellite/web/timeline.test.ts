import assert from "node:assert/strict"
import { test } from "node:test"
import { calendar, fold } from "./calendar.ts"
import type { Pass } from "./passes.ts"
import { heardHz, step } from "./passes.ts"
import { hourMarks, timeline } from "./timeline.ts"

const pass = (over: Partial<Pass> = {}): Pass => ({
  satellite: 25544, name: "ISS (ZARYA)", start: 1000, upAtStart: false, startAzimuth: 222, end: 1600, upAtEnd: false,
  endAzimuth: 59, peak: 1300, peakAzimuth: 140, peakElevation: 45, peakLat: 38, peakLon: -70, footprintKm: 2200,
  sky: [], track: [], byEye: [], ...over,
})

test("overlapping passes go on rows of their own, and a free row is used again", () => {
  const bars = timeline([pass({ start: 3000, end: 3600 }), pass(), pass({ satellite: 2, start: 1500, end: 2000 })], 0, 4000)
  assert.deepEqual(bars.map(b => [b.pass.start, b.lane]), [[1000, 0], [1500, 1], [3000, 0]])
  assert.deepEqual([bars[0]!.left, bars[0]!.width.toFixed(6), bars[0]!.height], [0.25, "0.150000", 0.5])
})

test("a pass over the edge is cut there, and others are left out", () => {
  const bars = timeline([pass({ start: -500, end: 1000 }), pass({ start: 3900, end: 9000 }), pass({ start: 4000, end: 4100 })], 0, 4000)
  assert.deepEqual(bars.map(b => [b.left, b.left + b.width]), [[0, 0.25], [0.975, 1]])
})

test("hours are marked on the clock shown", () => {
  assert.deepEqual(hourMarks(1222038000, 1222038000 + 12 * 3600, 6, false).map(m => m.hour), [0, 6])
  assert.equal(hourMarks(0, 86400, 3, false).length, 8)
})

test("the calendar has coming passes and reminds only for high ones", () => {
  const low = pass({ satellite: 2, name: "A, B; C\\D", start: 9000, end: 9500, peakElevation: 12 })
  const text = calendar([pass(), low, pass({ start: 100 }), pass({ upAtStart: true })], new Map([[25544, 0]]), { leadMin: 10, minPeak: 30 }, 500)
  assert.ok(text.startsWith("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n") && text.endsWith("END:VCALENDAR\r\n"))
  assert.equal(text.match(/BEGIN:VEVENT/g)!.length, 2)
  assert.equal(text.match(/TRIGGER:-PT10M/g)!.length, 1)
  assert.match(text, /DTSTART:19700101T001640Z\r\nDTEND:19700101T002640Z/)
  assert.ok(text.includes("SUMMARY:A\\, B\\; C\\\\D pass\\, 12°"))
  const plain = text.replace(/\r\n /g, "")
  assert.match(plain, /peaks at 45° in the SE at 1970-01-01 00:21:40Z\\nSets 59° NE\\nPredicted from elements of 1970-01-01\./)
  assert.ok(text.split("\r\n").every(l => new TextEncoder().encode(l).length <= 75))
})

test("folding keeps every character whole", () => {
  const line = `X:${"°é".repeat(60)}`
  assert.equal(fold(line).replace(/\r\n /g, ""), line)
  assert.equal(fold("short"), "short")
})

test("the frequency heard follows the range rate", () => {
  // The figures of the command line's Doppler example.
  assert.equal(heardHz(435_850_000, -6.951), 435_860_106)
  assert.equal(heardHz(145_800_000, 5), 145_797_568)
})

test("stepping goes round the satellites that have a pass", () => {
  const passes = [pass({ satellite: 3, name: "C" }), pass({ satellite: 1, name: "B" }), pass({ satellite: 2, name: "A" }), pass({ satellite: 1, name: "B", start: 9000 })]
  assert.equal(step(passes, passes[0], 1)!.name, "A")
  assert.equal(step(passes, passes[3], 1)!.name, "C")
  assert.equal(step(passes, passes[2], -1)!.name, "C")
  assert.equal(step([], undefined, 1), undefined)
})
