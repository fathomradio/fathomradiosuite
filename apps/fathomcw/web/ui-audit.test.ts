import { test } from "node:test"
import assert from "node:assert/strict"
import { Coalescer, clickAction, movedTooFar } from "./src/click-guard.ts"
import { describeSource, statusLine } from "./src/status-line.ts"

test("a double-click tunes once", () => {
  // The browser sends click (detail 1), click (detail 2), then dblclick.
  const tune = [clickAction("tune", 1, false), clickAction("tune", 2, false), clickAction("tune", 0, true)]
  assert.deepEqual(tune, ["tune", "none", "none"])
  const follow = [clickAction("follow", 1, false), clickAction("follow", 2, false), clickAction("follow", 0, true)]
  assert.deepEqual(follow, ["follow", "none", "tune"])
  // A triple-click adds nothing.
  assert.equal(clickAction("tune", 3, false), "none")
  // Keyboard activation reports detail 0 and still counts.
  assert.equal(clickAction("tune", 0, false), "tune")
})

test("a drag is not a click", () => {
  assert.equal(movedTooFar(null, 10, 10), false)
  assert.equal(movedTooFar({ x: 100, y: 100 }, 103, 102), false)
  assert.equal(movedTooFar({ x: 100, y: 100 }, 140, 100), true)
})

test("identical requests close together are sent once", async () => {
  let now = 0
  let sent = 0
  const gate = new Coalescer<number>(250, () => now)
  const send = () => Promise.resolve(++sent)
  const a = gate.run("14025000", send)
  now = 100
  const b = gate.run("14025000", send)
  assert.equal(a, b)
  now = 120
  await gate.run("7025000", send)
  now = 140
  await gate.run("14025000", send)
  now = 500
  await gate.run("14025000", send)
  assert.equal(sent, 4, "a different target in between, or a later repeat, is sent again")
})

test("the status line keeps messages over the receiver summary", () => {
  const summary = "Live · audio from stdin, 8 kHz · 6 signals"
  assert.equal(statusLine("Tuned the radio.", true, summary), "Tuned the radio.")
  assert.equal(statusLine("Tuned the radio.", false, summary), summary)
  assert.equal(statusLine("Drop a recording to copy it offline.", false, ""), "Drop a recording to copy it offline.")
  assert.equal(describeSource("stdin pcm", 8000), "audio from stdin, 8 kHz")
  assert.equal(describeSource("audio input", 44100), "audio from the sound card, 44.1 kHz")
  assert.equal(describeSource("rtl_tcp"), "RTL-SDR over rtl_tcp")
})

test("a stopped listener input is reported, a healthy one is not", async () => {
  const { inputProblem, listenerDiagnostics } = await import("./src/listener-health.ts")
  assert.equal(inputProblem({ source: "stdin pcm", sourceState: "running", lastSampleAgeMs: 400 }), null)
  assert.equal(inputProblem({ source: "stdin pcm", sourceState: "running", lastSampleAgeMs: 4200 }), null, "normal gaps between sample stamps")
  assert.equal(inputProblem({ source: "stdin pcm", sourceState: "idle", sourceError: "stdin closed", lastSampleAgeMs: 10018 }), "Input stopped: stdin closed")
  assert.equal(inputProblem({ source: "audio input", sourceState: "stalled", lastSampleAgeMs: 7000 }), "Input stopped: stalled")
  assert.equal(inputProblem({ source: "idle", sourceState: "idle" }), null, "a listener with no source has nothing to stop")
  assert.equal(inputProblem(null), null)
  const text = listenerDiagnostics({ source: "stdin pcm", sourceState: "running", lastSampleAgeMs: 900, decoder: { channels: 6, workers: 3, load: 0.28 }, memory: { rssMb: 24.5, peakRssMb: 39 } }).join("\n")
  assert.match(text, /input: stdin pcm, running/)
  assert.match(text, /decoder: 6 channels, 3 workers/)
  assert.match(text, /memory: 24.5 MB, peak 39.0 MB/)
  assert.deepEqual(listenerDiagnostics(null), ["Listener", "  not answering"])
})

test("RIT is clamped to ±9999 Hz and junk keeps the old value", async () => {
  const { clampRit } = await import("./src/field-limits.ts")
  assert.equal(clampRit("500", 0), 500)
  assert.equal(clampRit("999999", 0), 9999)
  assert.equal(clampRit("-20000", 0), -9999)
  assert.equal(clampRit("abc", 120), 120)
  assert.equal(clampRit(" -35 ", 0), -35)
})

test("the spot list starts newest first", async () => {
  const { DEFAULT_SPOT_QUERY } = await import("./src/spots-view.ts")
  assert.equal(DEFAULT_SPOT_QUERY.sort, "utc")
  assert.equal(DEFAULT_SPOT_QUERY.descending, true)
})

test("typed numbers are checked on blur: junk keeps the old value, out of range clamps", async () => {
  const { checkNumber, rangeNote } = await import("./src/field-limits.ts")
  assert.deepEqual(checkNumber("600", 700, 100, 3000), { value: 600, note: "" })
  assert.equal(checkNumber("5", 700, 100, 3000).value, 100)
  assert.match(checkNumber("5", 700, 100, 3000).note, /lowest/)
  assert.equal(checkNumber("abc", 116000, -1e7, 1e7, false).value, 116000)
  assert.match(checkNumber("abc", 0, 1, 1440).note, /Enter a number/)
  assert.equal(checkNumber("-5", 10, 1, 1440).value, 1)
  assert.equal(checkNumber("12.5", 0, -1e7, 1e7, false).value, 12.5)
  assert.equal(checkNumber("12abc", 3, 1, 10).value, 3, "trailing junk is not a number")
  assert.match(rangeNote(40, 10, "WPM"), /above the upper/)
  assert.equal(rangeNote(40, 0, "WPM"), "", "0 means no limit")
  assert.equal(rangeNote(300, 900, "Hz"), "")
})

test("watch list notes keep their case", async () => {
  const { parseWatchList, watched } = await import("./src/watchlist.ts")
  const rules = parseWatchList("w1amxy # Club station")
  assert.ok(watched("W1AMXY", rules))
})
