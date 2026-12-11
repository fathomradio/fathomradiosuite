import assert from "node:assert/strict"
import test from "node:test"
import { ColumnRing, absorbColumns } from "./src/column-ring.ts"
import { capText, clearCopy, copyPieces, followChannels, toggleLock, unsureCalls } from "./src/copy-pane.ts"
import { applySpotFeed, mergeSpots, sortSpots, spotsToAdif, spotsToCsv, type TrackedSpot } from "./src/spots-view.ts"
import { dbWindow, niceTicks, nudgeHz, offsetHzInView, readWaterfall, visibleBins, writeWaterfall, DEFAULT_WATERFALL } from "./src/waterfall-view.ts"
import type { Channel, Spot } from "./src/types.ts"

test("arrow keys step 10 Hz, and shift steps 50 Hz", () => {
  assert.equal(nudgeHz(false), 10)
  assert.equal(nudgeHz(true), 50)
})

test("waterfall settings survive a reload and reject junk", () => {
  const saved = readWaterfall(JSON.stringify({ ...DEFAULT_WATERFALL, zoom: 4, palette: "heat", paused: true }))
  assert.equal(saved.zoom, 4)
  assert.equal(saved.palette, "heat")
  assert.equal(saved.paused, true)
  assert.equal(readWaterfall("{").palette, "ocean")
  assert.equal(readWaterfall(JSON.stringify({ zoom: 99, floor: -3 })).zoom, 64)
})

test("zoom centers the window and a click fraction stays inside it", () => {
  const view = { ...DEFAULT_WATERFALL, zoom: 2, centerHz: 1000 }
  const window = visibleBins(0, 10, 200, view)
  assert.ok(window.bin1 - window.bin0 <= 100)
  assert.ok(window.minHz <= 1000)
  const hz = offsetHzInView(0.5, 0, 10, 200, view)
  assert.ok(hz >= window.minHz)
  assert.ok(hz <= window.minHz + (window.bin1 - window.bin0) * 10)
})

test("waterfall levels follow the noise or stay where they are set", () => {
  const auto = { ...DEFAULT_WATERFALL, autoRange: true, wfAutoMinDb: -2, wfAutoMaxDb: 30 }
  assert.deepEqual(dbWindow(auto, "waterfall", -110), { lo: -112, hi: -80 })
  // Before any noise is measured, the fixed levels apply.
  assert.deepEqual(dbWindow(auto, "waterfall", null), { lo: auto.wfMinDb, hi: auto.wfMaxDb })
  const fixed = { ...DEFAULT_WATERFALL, autoRange: false, specMinDb: -150, specMaxDb: -40 }
  assert.deepEqual(dbWindow(fixed, "spectrum", -110), { lo: -150, hi: -40 })
})

test("display settings are saved, and bad ones fall back", () => {
  const view = { ...DEFAULT_WATERFALL, fftSize: 65536, fftWindow: "blackman" as const, rate: 12, peakHold: true, palette: "user-mine" }
  const back = readWaterfall(writeWaterfall(view))
  assert.equal(back.fftSize, 65536)
  assert.equal(back.fftWindow, "blackman")
  assert.equal(back.rate, 12)
  assert.equal(back.peakHold, true)
  assert.equal(back.palette, "user-mine")
  const junk = readWaterfall(JSON.stringify({ fftSize: 1000, fftWindow: "kaiser", rate: 900, wfMinDb: -50, wfMaxDb: -60 }))
  assert.equal(junk.fftSize, 0)
  assert.equal(junk.fftWindow, "nuttall")
  assert.equal(junk.rate, 60)
  assert.equal(junk.wfMinDb, DEFAULT_WATERFALL.wfMinDb)
  assert.equal(junk.wfMaxDb, DEFAULT_WATERFALL.wfMaxDb)
})

test("the frequency scale is labelled at round kHz and relabels as it zooms", () => {
  const wide = niceTicks(7000, 7003)
  assert.deepEqual(
    wide.map((tick) => tick.label),
    ["7000.5", "7001.0", "7001.5", "7002.0", "7002.5"],
  )
  const zoomed = niceTicks(7010.2, 7010.5)
  assert.ok(zoomed.length >= 4)
  assert.ok(zoomed.every((tick) => /\.\d{2}$/.test(tick.label)))
  // Lower sideband runs backwards: labels still sit where their frequency is.
  const reversed = niceTicks(7003, 7000)
  const mark = reversed.find((tick) => tick.label === "7001.0")
  assert.ok(mark && Math.abs(mark.fraction - 2 / 3) < 1e-9)
})

test("absorbing columns replaces the passband and keeps a fixed history", () => {
  const ring = new ColumnRing()
  assert.equal(absorbColumns(ring, 2, 4, [1, 1, 2, 2], 1, true), 2)
  assert.equal(absorbColumns(ring, 2, 4, [9, 9], 1, true), 1)
  assert.deepEqual(Array.from(ring.snapshot()), [9, 9])
})

test("the column ring overwrites the oldest column instead of concatenating", () => {
  const ring = new ColumnRing()
  ring.reset(2, 2)
  assert.equal(ring.push([1, 2, 3, 4]), 2)
  assert.equal(ring.push([5, 6]), 1)
  assert.deepEqual(Array.from(ring.snapshot()), [3, 4, 5, 6])
})

test("each column keeps its own dB range, through a resize and a retune", () => {
  const ring = new ColumnRing()
  absorbColumns(ring, 2, 4, [1, 1], 1, true, [-120, -20])
  absorbColumns(ring, 2, 4, [2, 2], 1, false, [-110, -10])
  assert.deepEqual(ring.range(0), [-120, -20])
  assert.deepEqual(ring.range(1), [-110, -10])
  const before = ring.epoch
  // A longer history keeps what is there with its ranges.
  absorbColumns(ring, 2, 8, [3, 3], 1, false, [-100, 0])
  assert.equal(ring.length, 3)
  assert.deepEqual(ring.range(0), [-120, -20])
  assert.deepEqual(ring.range(2), [-100, 0])
  assert.ok(ring.epoch > before)
  const written = ring.written
  ring.shift(1)
  assert.deepEqual(Array.from(ring.row(2)), [0, 3])
  assert.equal(ring.written, written)
  assert.deepEqual(Array.from(ring.recent(2)), [0, 2, 0, 3])
  assert.deepEqual(ring.recentRanges(1), [[-100, 0]])
})

test("locked copy stays put and the buffer is capped", () => {
  const channels: Channel[] = [
    { id: 1, frequencyHz: 700, wpm: 20, snrDb: 10, text: "CQ", callsigns: [] },
    { id: 2, frequencyHz: 900, wpm: 18, snrDb: 8, text: "DE", callsigns: [] },
  ]
  let rows = followChannels([], channels, false)
  rows = toggleLock(rows, 1)
  const next = followChannels(rows, [{ ...channels[0], text: "CQ DE W1AXXY" }, channels[1]], false)
  assert.equal(next[0].text, "CQ")
  assert.equal(next[1].text, "DE")
  assert.equal(followChannels(next, channels, true)[1].text, "DE")
  assert.equal(clearCopy(next)[1].text, "")
  assert.equal(capText("x".repeat(5000)).length, 4000)
})

function spot(call: string, khz: number, wpm = 20): Spot {
  return {
    callsign: call,
    frequencyKhz: khz,
    frequencyHz: 400,
    wpm,
    snrDb: 12,
    timeUtc: "1730",
    text: "CQ",
    confirmed: call === "W1AXXY",
  }
}

test("spots age out, sort, and export to CSV and ADIF", () => {
  const now = 10_000
  let rows = mergeSpots([], [spot("W1AXXY", 7000.4), spot("K8AXLR", 14025)], now, 1000)
  rows = mergeSpots(rows, [spot("W1AXXY", 7000.4)], now + 2000, 1000)
  assert.equal(rows.length, 1)
  assert.equal(rows[0].callsign, "W1AXXY")
  const tracked = [
    { ...spot("K8AXLR", 14025, 30), seenAt: 1 },
    { ...spot("W1AXXY", 7000.4, 18), seenAt: 2 },
  ] as TrackedSpot[]
  const sorted = sortSpots(tracked, { band: "", call: "", validity: "all", sort: "khz", descending: false })
  assert.equal(sorted[0].callsign, "W1AXXY")
  const csv = spotsToCsv(sorted)
  assert.ok(csv.startsWith("call,khz"))
  assert.ok(csv.includes("W1AXXY,7000.4"))
  const hidden = new Set<string>()
  const cleared = applySpotFeed(tracked, tracked, now, 10_000, hidden)
  hidden.add("W1AXXY|7000.4")
  const afterClear = applySpotFeed(cleared, tracked, now, 10_000, hidden)
  assert.equal(afterClear.some((row) => row.callsign === "W1AXXY"), false)
  const adif = spotsToAdif([tracked[1]], "20261122")
  assert.ok(adif.includes("<CALL:4>W1AXXY"))
  assert.ok(adif.includes("<MODE:2>CW"))
  assert.ok(adif.includes("<QSO_DATE:8>20261122"))
  assert.ok(adif.includes("<EOR>"))
  // Heard, not worked: marked SWL, and reading it back as a log adds no contact.
  assert.ok(adif.includes("<SWL:1>Y"))
})

test("a retune slides the waterfall history instead of doubling traces", async () => {
  const { retuneShiftBins } = await import("./src/column-ring.ts")
  const ring = new ColumnRing()
  ring.reset(8, 4)
  ring.push([0, 0, 9, 0, 0, 0, 0, 0])
  ring.push([0, 0, 9, 0, 0, 0, 0, 0])
  // Dial down 20 Hz with 10 Hz bins: in CW every station sounds 20 Hz higher.
  const by = retuneShiftBins(7025.0, 7024.98, 10, 1)
  assert.equal(by, 2)
  ring.shift(by)
  assert.deepEqual(Array.from(ring.snapshot()), [0, 0, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0, 9, 0, 0, 0])
  // CW-R flips the direction.
  assert.equal(retuneShiftBins(7025.0, 7024.98, 10, -1), -2)
  ring.shift(-4)
  assert.deepEqual(Array.from(ring.snapshot()), [9, 0, 0, 0, 0, 0, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0])
  // Same dial: nothing moves. A jump wider than the passband clears it.
  assert.equal(retuneShiftBins(7025.0, 7025.0, 10, 1), 0)
  ring.shift(retuneShiftBins(7025.0, 7030.0, 10, 1))
  assert.equal(ring.length, 0)
})

test("call-shaped words nothing backs up are marked unsure in the copy", () => {
  // A bust beside the real call, and a broken report that looks like a call.
  assert.deepEqual([...unsureCalls("CQ TEST W9AXYZ W9AXYE", ["W9AXYZ"])], ["W9AXYE"])
  // Sent twice the same way, it is not a one-off bust.
  assert.equal(unsureCalls("CQ CQ DE W9AXYE W9AXYE K", []).size, 0)
  assert.deepEqual([...unsureCalls("UR RST IS7AXXN NAME JOE", [])], ["IS7AXXN"])
  // A confirmed call stays plain, in its portable form too.
  assert.equal(unsureCalls("CQ W1AXXY/4 K", ["W1AXXY"]).size, 0)
  assert.equal(unsureCalls("DE K8AXLR K", ["", "K8AXLR"]).size, 0)
  assert.deepEqual([...unsureCalls("CQ DE DL1AXAM", [])], ["DL1AXAM"])
  // Words that are not call-shaped are never marked.
  assert.equal(unsureCalls("CQ TEST 5NN TU EEE", []).size, 0)
  // A confirmed call with more run into it is its misread, even sent twice.
  assert.deepEqual([...unsureCalls("TESTK8AXLR K8AXLR TESTK8AXLR", ["K8AXLR"])], ["TESTK8AXLR"])
  assert.deepEqual([...unsureCalls("CQ K1ABCK K1ABC", ["K1ABC"])], ["K1ABCK"])
  // So is a word a letter or two off it, call-shaped or not.
  assert.deepEqual([...unsureCalls("K1ABC KWMABC TEST", ["K1ABC"])], ["KWMABC"])
  // Exchange words and short words next to a confirmed call stay plain.
  assert.equal(unsureCalls("K1ABC 5NN TU TEST CQ EEE", ["K1ABC"]).size, 0)
  // A slash part that is not a portable sign is a misread of the confirmed call.
  assert.deepEqual(
    [...unsureCalls("CQ DE W1AXXY/4 W1AXXY/S W1AXXY/4K W1AXXY/E W1AXXY/", ["W1AXXY/4", "W1AXXY"])].sort(),
    ["W1AXXY/", "W1AXXY/4K", "W1AXXY/E", "W1AXXY/S"],
  )
  // Another call area beside a confirmed portable call is its misread too.
  assert.deepEqual([...unsureCalls("W1AXXY/4 W1AXXY/5", ["W1AXXY/4"])], ["W1AXXY/5"])
  // Real portable forms of a confirmed home call stay plain.
  assert.equal(unsureCalls("CQ W1AXXY/P DL/W1AXXY W1AXXY/QRP W1AXXY/4", ["W1AXXY"]).size, 0)
  // A prefix that is call-shaped itself, and either form of the call confirmed.
  assert.equal(unsureCalls("CQ VP2E/W1AXXY VP2E/W1AXXY/P", ["W1AXXY"]).size, 0)
  assert.equal(unsureCalls("CQ VP2E/W1AXXY DL/W1AXXY", ["W1AXXY/4"]).size, 0)
  // A portable sign beside a confirmed call area is not its misread.
  assert.equal(unsureCalls("CQ W1AXXY/P W1AXXY/QRP", ["W1AXXY/4"]).size, 0)
  // A four-letter call only counts whole: W1AXXZ beside W1AXXY is not taken for it.
  assert.equal(unsureCalls("W1AXXZ W1AXXZ", ["W1AXXY"]).size, 0)
  const pieces = copyPieces("CQ W9AXYZ W9AXYE", ["W9AXYZ"])
  assert.equal(pieces.map((piece) => piece.text).join(""), "CQ W9AXYZ W9AXYE")
  assert.deepEqual(
    pieces.filter((piece) => piece.unsure).map((piece) => piece.text),
    ["W9AXYE"],
  )
})

test("the wheel zooms around the pointer and pans a zoomed view", async () => {
  const { zoomAt, panBy, visibleBins: vb } = await import("./src/waterfall-view.ts")
  const view = { ...DEFAULT_WATERFALL, fit: false }
  // 4000 Hz in 400 bins; zoom 2x with the pointer at a quarter.
  const z = zoomAt(view, 0.25, 2, 0, 10, 400)
  assert.equal(z.zoom, 2)
  const next = { ...view, ...z }
  const w = vb(0, 10, 400, next)
  const width = (w.bin1 - w.bin0) * 10
  // 1000 Hz was under the pointer and still is.
  assert.ok(Math.abs(w.minHz + 0.25 * width - 1000) <= 10)
  assert.deepEqual(zoomAt(next, 0.5, 0.25, 0, 10, 400), { zoom: 1, centerHz: null })
  // 400 bins stop at 400 / 64 = 6.25x, so the view never shows fewer than 64 bins.
  assert.equal(zoomAt(view, 0.5, 1000, 0, 10, 400).zoom, 6.25)
  assert.equal(zoomAt(view, 0.5, 1000, 0, 1, 8192).zoom, 64)
  const deep = vb(0, 10, 400, { ...view, zoom: 64 })
  assert.equal(deep.bin1 - deep.bin0, 64)
  const panned = panBy(next, 0.1, 0, 10, 400)
  assert.ok(panned.centerHz !== null && panned.centerHz > (z.centerHz ?? 0))
})
