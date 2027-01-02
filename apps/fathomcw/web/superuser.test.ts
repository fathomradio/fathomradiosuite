import { test } from "node:test"
import assert from "node:assert/strict"
import { newAlerts, parseWatchList, watched } from "./src/watchlist.ts"
import { BANDS, bandTarget, rememberBand } from "./src/bands.ts"
import { DEFAULT_PREFS, exportSettings, readBackup, readPrefs, startingMode, writePrefs } from "./src/prefs.ts"

test("watch list patterns", () => {
  const rules = parseWatchList("VP8*, */MM  K1A?C\n# friends\nW1AMXY # club\nbad-entry jA*")
  assert.deepEqual(rules.map((r) => r.text), ["VP8*", "*/MM", "K1A?C", "W1AMXY", "JA*"])
  assert.ok(watched("vp8axdx", rules))
  assert.ok(watched("G4AMXT/MM", rules))
  assert.ok(watched("K1ABC", rules))
  assert.ok(!watched("K1ABBC", rules))
  assert.ok(watched("JA1AMXT", rules))
  assert.ok(!watched("W1AMXYX", rules), "no wildcard means the whole call")
  assert.equal(watched("", rules), null)
  assert.deepEqual(parseWatchList(""), [])
})

test("alerts fire once per call and frequency per ten minutes, confirmed only", () => {
  const rules = parseWatchList("VP8*")
  const memory = new Map<string, number>()
  const s = (callsign: string, frequencyKhz: number, confirmed = true) => ({ callsign, frequencyKhz, confirmed })
  assert.equal(newAlerts([s("VP8AXDX", 7025.1, false)], rules, memory, 0).length, 0)
  assert.equal(newAlerts([s("VP8AXDX", 7025.1), s("K1ABC", 7030)], rules, memory, 0).length, 1)
  assert.equal(newAlerts([s("VP8AXDX", 7025.3)], rules, memory, 60_000).length, 0)
  assert.equal(newAlerts([s("VP8AXDX", 14025)], rules, memory, 60_000).length, 1, "a new band alerts again")
  assert.equal(newAlerts([s("VP8AXDX", 7025.1)], rules, memory, 11 * 60_000).length, 1)
  assert.equal(newAlerts([s("VP8AXDX", 7025.1)], [], memory, 0).length, 0)
})

test("band buttons open on the CW end or where you left the band", () => {
  assert.equal(bandTarget("40", {}), 7025)
  assert.equal(bandTarget("40", { "40": 7012.5 }), 7012.5)
  assert.equal(bandTarget("40", { "40": 14025 }), 7025, "a stale memory outside the band is ignored")
  assert.equal(bandTarget("2", {}), 144050)
  assert.equal(bandTarget("1.25", {}), null)
  const memory = rememberBand({}, 14033.2)
  assert.deepEqual(memory, { "20": 14033.2 })
  assert.equal(rememberBand(memory, 14033.2), memory)
  assert.equal(rememberBand(memory, 9000), memory, "out of band is not remembered")
  for (const band of BANDS) assert.ok(band.cwKhz >= band.lowKhz && band.cwKhz <= band.highKhz, band.name)
})

test("prefs read back, clamp, and survive junk", () => {
  assert.deepEqual(readPrefs(null), DEFAULT_PREFS)
  assert.deepEqual(readPrefs("nope"), DEFAULT_PREFS)
  const round = readPrefs(writePrefs({ ...DEFAULT_PREFS, theme: "night", textScale: 1.2, watchList: "VP8*", bandMemory: { "40": 7012 } }))
  assert.equal(round.theme, "night")
  assert.equal(round.textScale, 1.2)
  assert.equal(round.watchList, "VP8*")
  assert.deepEqual(round.bandMemory, { "40": 7012 })
  const odd = readPrefs(JSON.stringify({ theme: "pink", textScale: 9, click: "explode", bandMemory: { "40": "x" }, minSnrDb: -5 }))
  assert.equal(odd.theme, "system", "unknown themes follow the desktop")
  assert.equal(odd.textScale, 1.4)
  assert.equal(odd.click, "follow")
  assert.equal(odd.minSnrDb, 0)
  assert.deepEqual(odd.bandMemory, {})
})

test("desktop starts live, the browser offline, unless the operator chose", () => {
  assert.equal(startingMode(DEFAULT_PREFS, true), "live")
  assert.equal(startingMode(DEFAULT_PREFS, false), "offline")
  assert.equal(startingMode({ ...DEFAULT_PREFS, lastMode: "offline" }, true), "offline")
  assert.equal(startingMode({ ...DEFAULT_PREFS, startMode: "live", lastMode: "offline" }, false), "live")
})

test("settings backup round-trips and keeps the API token out", () => {
  const data: Record<string, string> = { "fathom.prefs": "{}", "fathom.settings": "{\"pitchHz\":650}", "fathom.apiToken": "secret", other: "x" }
  const keys = Object.keys(data)
  const storage = { length: keys.length, key: (n: number) => keys[n] ?? null, getItem: (k: string) => data[k] ?? null }
  const backup = exportSettings(storage, new Date(0))
  assert.deepEqual(Object.keys(backup.settings).sort(), ["fathom.prefs", "fathom.settings"])
  assert.deepEqual(readBackup(JSON.stringify(backup)), backup.settings)
  assert.throws(() => readBackup("{}"), /not a FathomCW settings backup/)
  assert.throws(() => readBackup("garbage"), /not JSON/)
  assert.throws(() => readBackup(JSON.stringify({ app: "fathom", settings: { "fathom.apiToken": "x" } })), /no settings/)
})

test("standing spot filters", async () => {
  const { limitSpots } = await import("./src/spots-view.ts")
  const s = (callsign: string, text: string, snrDb: number, wpm: number) =>
    ({ callsign, text, snrDb, wpm, frequencyKhz: 7025, frequencyHz: 600, timeUtc: "1200", seenAt: 0 })
  const rows = [s("A1A", "CQ DE A1A", 20, 25), s("B2B", "TU 5NN", 30, 30), s("C3C", "TEST C3C", 5, 40)]
  const all = { cqOnly: false, minSnrDb: 0, wpmMin: 0, wpmMax: 0 }
  assert.equal(limitSpots(rows, all).length, 3)
  assert.deepEqual(limitSpots(rows, { ...all, cqOnly: true }).map((r) => r.callsign), ["A1A", "C3C"])
  assert.deepEqual(limitSpots(rows, { ...all, minSnrDb: 10 }).map((r) => r.callsign), ["A1A", "B2B"])
  assert.deepEqual(limitSpots(rows, { ...all, wpmMin: 26, wpmMax: 35 }).map((r) => r.callsign), ["B2B"])
})

test("the desktop app caps the frame rate at 30 until the operator picks one", () => {
  // A saved 0 from before there was a choice is the old default.
  assert.equal(readPrefs(JSON.stringify({ maxFps: 0 }), true).maxFps, 30)
  assert.equal(readPrefs(null, true).maxFps, 30)
  assert.equal(readPrefs(null, false).maxFps, 0)
  // Any rate the operator chose is kept, Match display included.
  assert.equal(readPrefs(JSON.stringify({ maxFps: 0, maxFpsSet: true }), true).maxFps, 0)
  assert.equal(readPrefs(JSON.stringify({ maxFps: 60 }), true).maxFps, 60)
  assert.equal(readPrefs(null).liveSquelchDb, 3)
  assert.equal(readPrefs(JSON.stringify({ liveSquelchDb: 0 })).liveSquelchDb, 0)
})
