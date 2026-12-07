import { test } from "node:test"
import assert from "node:assert/strict"
import { DEFAULT_MONITOR, chainGain, monitorCenter, monitorGain, monitorLevel, monitorStages, readMonitor, writeMonitor } from "./src/monitor.ts"
import { describeFeed, feedable } from "./src/spot-feed.ts"
import type { Spot } from "./src/types.ts"

const db = (x: number) => 20 * Math.log10(x)

for (const width of [100, 250, 500]) {
  test(`${width} Hz filter keeps the station flat and cuts neighbours`, () => {
    const rate = 48_000
    const stages = monitorStages(700, width, rate)
    assert.equal(stages.length, 4)
    const peak = chainGain(stages, 700, rate)
    const rel = (hz: number) => db(chainGain(stages, hz, rate) / peak)
    // Flat across the passband, about -3 dB at its edges.
    assert.ok(rel(700 + width / 4) > -0.5, `inside ${rel(700 + width / 4)}`)
    for (const edge of [700 - width / 2, 700 + width / 2]) assert.ok(Math.abs(rel(edge) + 3) < 1, `edge ${rel(edge)}`)
    // A neighbour 1.2 widths away is at least 20 dB down.
    assert.ok(rel(700 + 1.2 * width) < -20, `neighbour ${rel(700 + 1.2 * width).toFixed(1)} dB`)
    assert.ok(rel(700 - 1.2 * width) < -20, `neighbour ${rel(700 - 1.2 * width).toFixed(1)} dB`)
  })
}

test("wide passes everything and odd centres are clamped", () => {
  assert.ok(monitorStages(600, 0, 48_000).every((stage) => stage.type === "allpass"))
  assert.equal(monitorCenter(-450, 48_000), 450, "IQ offsets are signed")
  assert.equal(monitorCenter(30, 8_000), 100)
  assert.equal(monitorCenter(5_000, 8_000), 3_900)
  assert.equal(monitorCenter(Number.NaN, 48_000), 600)
  assert.ok(monitorStages(100, 500, 8_000).every((stage) => stage.frequency >= 20 && stage.Q > 0))
})

test("gain is silent when off and squared when on", () => {
  assert.equal(monitorGain(false, 1), 0)
  assert.equal(monitorGain(true, 0), 0)
  assert.equal(monitorGain(true, 0.5), 1)
  assert.equal(monitorGain(true, 2), 4)
})

test("monitor prefs round-trip and reject junk", () => {
  assert.deepEqual(readMonitor(writeMonitor({ widthHz: 100, volume: 0.8, agc: true })), { widthHz: 100, volume: 0.8, agc: true })
  assert.deepEqual(readMonitor(writeMonitor({ widthHz: 0, volume: 0, agc: false })), { widthHz: 0, volume: 0, agc: false })
  // Settings saved before the AGC existed turn it on.
  assert.deepEqual(readMonitor('{"widthHz":100,"volume":0.8}'), { widthHz: 100, volume: 0.8, agc: true })
  assert.deepEqual(readMonitor('{"widthHz":333,"volume":9}'), DEFAULT_MONITOR)
  assert.deepEqual(readMonitor("not json"), DEFAULT_MONITOR)
})

const spot = (callsign: string, confirmed?: boolean): Spot => ({
  callsign,
  frequencyKhz: 7025,
  frequencyHz: 600,
  wpm: 24,
  snrDb: 18,
  timeUtc: "1200",
  text: "",
  confirmed,
})

test("only confirmed calls go to the logger feed", () => {
  const out = feedable([spot("K1ABC", true), spot("W2AXYZ", false), spot("N3Q"), spot("  ", true)])
  assert.deepEqual(
    out.map((s) => s.callsign),
    ["K1ABC"],
  )
})

test("feed status reads plainly", () => {
  const base = { listening: true, address: "127.0.0.1:7300", clients: 1, call: "K1ABC", sent: 4, error: null }
  assert.equal(describeFeed(base), "Telnet 127.0.0.1:7300 · 1 logger connected · 4 sent")
  assert.equal(describeFeed({ ...base, clients: 0 }), "Telnet 127.0.0.1:7300 · 0 loggers connected · 4 sent")
  assert.match(describeFeed({ ...base, listening: false, error: "telnet 127.0.0.1:7300: address in use" }), /Spot port off/)
})

test("with the AGC levelling, the filter makeup is not applied twice", () => {
  assert.equal(monitorLevel(true, 0.5, true, 40), monitorGain(true, 0.5))
  assert.equal(monitorLevel(true, 0.5, false, 40), monitorGain(true, 0.5) * 40)
  assert.equal(monitorLevel(false, 0.5, true, 40), 0)
})
