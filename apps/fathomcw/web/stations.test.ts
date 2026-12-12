import assert from "node:assert/strict"
import test from "node:test"
import { looksLikeCall, markCopy, nextStation, occupiedBand, stationAt, stationMarks } from "./src/stations.ts"
import { DEFAULT_WATERFALL, fractionInView, readWaterfall, visibleBins, writeWaterfall } from "./src/waterfall-view.ts"
import type { Channel, Spot } from "./src/types.ts"

// CW, carrier dial at 7025 kHz, 600 Hz pitch.
const rfOf = (offset: number) => 7_025_000 + offset - 600

function channel(id: number, hz: number, text: string, callsigns: string[] = []): Channel {
  return { id, frequencyHz: hz, wpm: 25, snrDb: 15, text, callsigns }
}

function spot(call: string, hz: number, confirmed: boolean): Spot {
  return {
    callsign: call,
    frequencyKhz: Math.round(rfOf(hz) / 100) / 10,
    rfHz: rfOf(hz),
    frequencyHz: hz,
    wpm: 25,
    snrDb: 15,
    timeUtc: "1200",
    text: "",
    confirmed,
  }
}

test("each trace is named by the call it sends, a confirmed spot winning", () => {
  const marks = stationMarks(
    [
      channel(3, 1300, "CQ TEST DE K8AXLR K8AXLR", ["K8AXLR"]),
      channel(1, 600, "TU 5NN", []),
      channel(2, 900, "DE N7AXZR N7AXZR K", ["N7AXZR"]),
    ],
    [spot("W1AMXY", 605, true), spot("N7AXZQ", 900, false)],
    rfOf,
  )
  assert.deepEqual(
    marks.map((m) => [m.id, m.call, m.confirmed, m.calling]),
    [
      [1, "W1AMXY", true, false],
      [2, "N7AXZR", false, false],
      [3, "K8AXLR", false, true],
    ],
  )
  assert.equal(marks[0].rfHz, 7_025_000)
})

test("a clipped call loses to the one heard more often", () => {
  const [mark] = stationMarks(
    [channel(1, 2720, "CQ DE K6AXS K6AXSS K", ["K6AXS", "K6AXSS"])],
    [spot("K6AXSS", 2720, false), spot("K6AXS", 2722, false), spot("K6AXSS", 2719, false)],
    rfOf,
  )
  assert.equal(mark.call, "K6AXSS")
})

test("up and down step to the next station, and stop at the band edge", () => {
  const marks = stationMarks([channel(1, 600, ""), channel(2, 900, ""), channel(3, 1300, "")], [], rfOf)
  assert.equal(nextStation(marks, rfOf(600), 1)?.id, 2)
  assert.equal(nextStation(marks, rfOf(905), 1)?.id, 3, "a few hertz off a station is still on it")
  assert.equal(nextStation(marks, rfOf(1300), 1), null)
  assert.equal(nextStation(marks, rfOf(1300), -1)?.id, 2)
  assert.equal(nextStation(marks, -Infinity, 1)?.id, 1, "from nowhere, up starts at the bottom")
  assert.equal(stationAt(marks, rfOf(890))?.id, 2)
  assert.equal(stationAt(marks, rfOf(1100)), null)
})

test("copy is split so calls, cue words and reports stand out", () => {
  const parts = markCopy("CQ TEST DE K8AXLR K8AXLR 5NN 599 TU", ["K8AXLR"])
  const kinds = parts.filter((p) => p.text.trim()).map((p) => `${p.text}:${p.kind}`)
  assert.deepEqual(kinds, ["CQ:cue", "TEST:cue", "DE:cue", "K8AXLR:call", "K8AXLR:call", "5NN:report", "599:report", "TU:cue"])
  assert.equal(parts.map((p) => p.text).join(""), "CQ TEST DE K8AXLR K8AXLR 5NN 599 TU")
})

test("a filtered receiver's passband is found, so the view can fit it", () => {
  // 48 kHz sound card: 2048 bins of 11.7 Hz, receiver audio only to 3 kHz.
  const bins = 2048
  const binHz = 11.71875
  const cols = 30
  const columns = new Uint8Array(bins * cols)
  for (let t = 0; t < cols; t += 1)
    for (let b = 0; b < bins; b += 1) columns[t * bins + b] = b * binHz > 250 && b * binHz < 3000 ? 40 : 0
  const band = occupiedBand(columns, bins, cols, binHz, 0)
  assert.ok(band)
  assert.ok(band.lowHz <= 250 && band.lowHz >= 0)
  assert.ok(band.highHz >= 3000 && band.highHz <= 3500)
  // Noise across the whole band: nothing to fit.
  columns.fill(40)
  assert.equal(occupiedBand(columns, bins, cols, binHz, 0), null)

  const view = { ...DEFAULT_WATERFALL, band }
  const window = visibleBins(0, binHz, bins, view)
  assert.ok(window.minHz <= 250)
  assert.ok((window.bin1 - window.bin0) * binHz < 3600)
  assert.ok(Math.abs((fractionInView(1600, 0, binHz, bins, view) ?? -1) - 0.5) < 0.1)
  assert.equal(fractionInView(9000, 0, binHz, bins, view), null)
  // Fitting off shows everything again.
  assert.equal(visibleBins(0, binHz, bins, { ...view, fit: false }).bin1, bins)
})

test("fit is saved, the measured band is not", () => {
  const saved = writeWaterfall({ ...DEFAULT_WATERFALL, fit: false, band: { lowHz: 0, highHz: 3000 } })
  assert.equal(JSON.parse(saved).band, undefined)
  assert.equal(readWaterfall(saved).fit, false)
  assert.equal(readWaterfall(null).fit, true)
})

test("fitting reads levels in dB, and a few loud stations do not narrow the view", () => {
  const bins = 4096
  const binHz = 5.86
  const cols = 20
  // Bytes at 0.5 dB: plain noise near byte 40 everywhere, plus a dozen loud carriers.
  const columns = new Uint8Array(bins * cols).fill(40)
  for (let t = 0; t < cols; t += 1) for (const b of [600, 610, 640, 700, 760, 800, 900, 950, 1100, 1300, 1500, 1700]) columns[t * bins + b] = 120
  assert.equal(occupiedBand(columns, bins, cols, binHz, 0, [[-130, -2.5]]), null)
  // A 2.7 kHz passband 25 dB above an empty card.
  for (let t = 0; t < cols; t += 1)
    for (let b = 0; b < bins; b += 1) columns[t * bins + b] = b * binHz > 300 && b * binHz < 3000 ? 90 : 40
  const band = occupiedBand(columns, bins, cols, binHz, 0, [[-130, -2.5]])
  assert.ok(band && band.lowHz <= 300 && band.highHz >= 3000 && band.highHz <= 3600)
})

test("special-event, short and portable calls look like calls", () => {
  for (const call of [
    "N3Q", "AA1X", "DL1AMXT", "5B4AMXT", "S50X", "S52AMXB", "VX3AMXTEST", "XK2AMXTOWN", "CF150AMX", "XM2026AMX", "W100AMX",
    "GB1000AMX", "8J150AMX", "VE3/K1AMXT", "K1AMXT/P", "K1AMXT/MM", "K1AMXT/QRP", "K1AMXT/1",
  ]) {
    assert.ok(looksLikeCall(call), call)
  }
  for (const word of ["K12ABC", "DL1AMXTEST", "TEST", "599", "W10000AMX"]) assert.ok(!looksLikeCall(word), word)
})
