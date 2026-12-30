import assert from "node:assert/strict"
import { test } from "node:test"
import type { SpaceWeather } from "./api.ts"
import { ageText, AURORA_OLD_MS, auroraRegions, keepWeather, RADAR_LATE_MS, RADAR_OLD_MS, radarNote, radarRegions, lastWeather, outlook, readSky, saveSky, skyFacts, storms, USABLE_OLD_MS, usableLegend, usableNote, usableRegions, warning } from "./sky.ts"

const quiet: SpaceWeather = {
  flux: 151, sunspots: null, day: "2026-01-02", aIndex: 48, issued: null, kp: [{ from: "2026-01-02T21:00:00Z", kp: 4.33 }],
  now: { day: "2026-01-03", r: 0, s: 0, g: 0 }, next: [{ day: "2026-01-04", r: null, s: null, g: 0 }], problems: [], fetchedMs: Date.parse("2026-01-03T00:30:00Z"),
}
const OFF = { weather: false, aurora: false, strength: 1, radar: false, usable: "" as const, sun: false, sunView: "195" }
const NOW = quiet.fetchedMs + 60_000
const store = () => {
  const all = new Map<string, string>()
  return { getItem: (k: string) => all.get(k) ?? null, setItem: (k: string, v: string) => void all.set(k, v) }
}

test("what is known is said, and what is missing is left out", () => {
  assert.deepEqual(skyFacts(quiet), [["Solar flux", "151"], ["A", "48"], ["Kp", "4.3 at 21–00 UTC"]])
  assert.deepEqual([warning(quiet, NOW), storms(quiet.now!), outlook(quiet, NOW)], ["", "", ""])
})

test("a storm is one from Kp 5 or on NOAA's scale", () => {
  const high = { ...quiet, kp: [{ from: "2026-01-02T21:00:00Z", kp: 5 }] }
  assert.equal(warning(high, NOW), "Geomagnetic storm")
  assert.equal(warning(high, NOW + 7 * 3_600_000), "", "an old answer warns of nothing")
  const now = { day: "2026-01-03", r: 1, s: 0, g: 2 }
  assert.equal(warning({ ...quiet, now }, NOW), storms(now))
  assert.equal(storms(now), "Moderate geomagnetic storm (G2), minor radio blackout (R1)")
  const next = { ...quiet, next: [{ day: "2026-01-04", r: null, s: null, g: 3 }] }
  assert.equal(outlook(next, NOW), "Forecast: 2026-01-04 strong geomagnetic storm (G3)")
  assert.equal(outlook(next, NOW + 3 * 86_400_000), "", "a day that is over is no forecast")
})

test("both are off at first, and the last answer stays for later", () => {
  const s = store()
  assert.deepEqual([readSky(s), lastWeather(s)], [OFF, null])
  saveSky({ ...OFF, weather: true, strength: 1.5, sunView: "304" }, s)
  keepWeather(quiet, s)
  assert.deepEqual([readSky(s), lastWeather(s)], [{ ...OFF, weather: true, strength: 1.5, sunView: "304" }, quiet])
  for (const bad of ["{", "7", "null", "[]", '{"weather":"yes","strength":"2","sunView":"../1"}']) {
    assert.deepEqual(readSky({ ...s, getItem: () => bad }), OFF)
    assert.equal(lastWeather({ ...s, getItem: () => bad }), null)
  }
})

test("the aurora is areas by level that stay on the map, and an old one is not shown", () => {
  const at = "2026-01-03T00:50:00Z"
  const aurora = { at, strips: [[0, 65, -180, -161], [2, 90, -180, 179]] as [number, number, number, number][], fetchedMs: 0 }
  const got = auroraRegions(aurora, Date.parse(at))
  assert.deepEqual(got.map((r) => [r.title, r.region.rings.length]), [["Aurora overhead: 10 to 29% likely", 2], ["Aurora overhead: 50% or more likely", 24]])
  for (const p of got.flatMap((r) => r.region.rings.flat())) assert.ok(p.lat <= 90 && p.lon >= -180 && p.lon <= 180)
  assert.deepEqual(auroraRegions(aurora, Date.parse(at) + AURORA_OLD_MS + 1), [])
  assert.deepEqual(auroraRegions(null, 0), [])
})

test("the radar is areas by level, says its time, and is not drawn once it is old", () => {
  const at = "2026-01-03T00:32:00Z"
  const from = Date.parse(at)
  const radar = { at, boxes: [[0, 410, 412, -725, -720], [2, 412, 413, -724, -723]] as [number, number, number, number, number][], fetchedMs: 0 }
  const got = radarRegions(radar, from)
  assert.deepEqual(got.map((r) => r.title), ["Weather radar: light echoes, from 20 dBZ", "Weather radar: heavy echoes, from 50 dBZ"])
  const ring = got[0]!.region.rings[0]!
  assert.deepEqual([Math.min(...ring.map((p) => p.lat)), Math.max(...ring.map((p) => p.lat)), Math.min(...ring.map((p) => p.lon)), Math.max(...ring.map((p) => p.lon))], [41, 41.2, -72.5, -72])
  assert.deepEqual(radarNote(radar, from + 240_000), { text: "Weather radar of the US at 00:32 UTC, 4 min ago", late: false })
  assert.equal(radarNote(radar, from + RADAR_LATE_MS + 1).late, true)
  assert.match(radarNote(radar, from + RADAR_OLD_MS + 1).text, /too old to draw$/)
  assert.deepEqual(radarRegions(radar, from + RADAR_OLD_MS + 1), [])
  assert.deepEqual(radarRegions(null, from), [])
})

test("the highest usable frequency is areas by band, and is not drawn once it is old", () => {
  const at = "2026-01-03T00:35:00Z"
  const from = Date.parse(at)
  // 14.1 MHz everywhere but in one square, with 28 MHz over 3000 km.
  const far = Array.from({ length: 72 * 72 }, (_, n) => (n === 52 * 72 + 21 ? 280 : 141))
  const usable = { at, up: far.map((n) => Math.round(n / 3)), far, fetchedMs: 0 }
  const got = usableRegions(usable, "far", from)
  assert.deepEqual(got.map((r) => r.title), ["Highest usable frequency over 3000 km: 14 to 18.068 MHz, up to 20 m", "Highest usable frequency over 3000 km: 28 to 50 MHz, up to 10 m"])
  assert.equal(got[1]!.region.rings.length, 1)
  const ring = got[1]!.region.rings[0]!
  assert.deepEqual([Math.min(...ring.map((p) => p.lat)), Math.max(...ring.map((p) => p.lat)), Math.min(...ring.map((p) => p.lon)), Math.max(...ring.map((p) => p.lon))], [40, 42.5, -75, -70])
  assert.deepEqual(usableLegend(usable, "far").map((l) => l.text), ["20 m", "10 m"])
  assert.deepEqual(usableLegend(usable, "up").map((l) => l.text), ["80 m", "40 m"])
  assert.deepEqual(usableNote(usable, "up", from + 1_200_000), { text: "Highest usable band straight up at 00:35 UTC, 20 min ago:", late: false })
  assert.match(usableNote(usable, "far", from + USABLE_OLD_MS + 1).text, /too old to draw$/)
  assert.deepEqual([usableRegions(usable, "", from), usableRegions(null, "far", from), usableRegions(usable, "far", from + USABLE_OLD_MS + 1)], [[], [], []])
})

test("the age is in words", () => {
  assert.deepEqual([ageText(0, 60_000), ageText(0, 3 * 3_600_000), ageText(0, 80 * 3_600_000)], ["1 min ago", "3 h ago", "3 days ago"])
})
