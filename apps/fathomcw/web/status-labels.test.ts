import { test } from "node:test"
import assert from "node:assert/strict"
import { receiverSummary, statusLine } from "./src/status-line.ts"
import { inputStoppedBanner, bandChoices, noAudioSummary, overloadBanner } from "./src/listener-health.ts"
import { addBookmark, bookmarkName } from "./src/bandplan.ts"
import { fileClock, spotFileSeconds, withFileTimes } from "./src/recording-time.ts"
import { labelWidthPx, placeStationLabels } from "./src/stations.ts"
import type { Channel, Spot } from "./src/types.ts"

test("Recording mode shows the recording's summary, never the listener's", () => {
  const live = "Live · audio from stdin, 8 kHz · 6 signals"
  const rec = "Recording · file.wav · audio · 4 signals"
  assert.equal(receiverSummary(true, rec, live), rec)
  assert.equal(statusLine("", false, receiverSummary(true, rec, live)), rec)
  assert.equal(receiverSummary(true, "", live), "", "no recording open yet")
  assert.equal(receiverSummary(false, rec, live), live)
})

test("a stalled input replaces the live signal count", () => {
  const health = { source: "stdin pcm", sourceState: "stalled", lastSampleAgeMs: 7200 }
  const noAudio = noAudioSummary(health)
  assert.equal(noAudio, "Live · no audio for 7 s (audio from stdin)")
  assert.equal(receiverSummary(false, "", "Live · audio from stdin, 8 kHz · 6 signals", noAudio), noAudio)
  assert.equal(noAudioSummary(null, "audio input"), "Live · no audio (audio from the sound card)")
})

test("the stopped-input banner says how long, from where, and what to check", () => {
  assert.equal(
    inputStoppedBanner({ source: "stdin pcm", sourceState: "stalled", lastSampleAgeMs: 7000 }),
    "No audio for 7 s (audio from stdin). Check the sound card, cable or radio.",
  )
  assert.equal(
    inputStoppedBanner({ source: "stdin pcm", sourceState: "idle", sourceError: "stdin closed", lastSampleAgeMs: 10018 }),
    "No audio: stdin closed (audio from stdin). Check the sound card, cable or radio.",
  )
  assert.equal(inputStoppedBanner(null, "rtl_tcp"), "No audio (RTL-SDR over rtl_tcp). Check the sound card, cable or radio.")
  assert.doesNotMatch(inputStoppedBanner({ source: "stdin pcm", sourceState: "stalled", lastSampleAgeMs: 7000 }), /stopped|stalled|pcm/)
})

test("an overloaded receiver is named by where it listens", () => {
  const forty = { address: "127.0.0.1:7312", centerKhz: 7030, overloaded: true }
  assert.equal(overloadBanner(null), null)
  assert.equal(overloadBanner({ bands: [{ ...forty, overloaded: false }] }), null)
  assert.equal(
    overloadBanner({ bands: [forty, { centerKhz: 14030, overloaded: false }, { address: "40 m", centerKhz: null, overloaded: true }] }),
    "Receiver overloaded (7030.0 kHz, 40 m). Stations can show where there are none. Turn its gain down.",
  )
})

test("a default bookmark name shows the frequency to 0.1 kHz", () => {
  const [mark] = addBookmark([], 28050, "")
  assert.equal(mark.label, "28050.0 kHz")
  assert.equal(bookmarkName({ khz: 28050, label: "28050.00 kHz" }), "28050.0 kHz", "saved with two decimals")
  assert.equal(bookmarkName({ khz: 28050, label: "Net" }), "Net")
})

const channel = (frequencyHz: number, text: string, start: number, callsigns: string[]): Channel => ({
  id: frequencyHz,
  frequencyHz,
  wpm: 20,
  snrDb: 12,
  text,
  callsigns,
  chars: [...text].map((ch, i) => ({ ch, timeSec: start + i * 0.3 })),
})

const spot = (callsign: string, frequencyHz: number): Spot => ({
  callsign,
  frequencyKhz: 7025,
  frequencyHz,
  wpm: 20,
  snrDb: 12,
  timeUtc: "1805",
  text: "",
})

test("recording spots show where in the file the call was last copied", () => {
  assert.equal(fileClock(0), "00:00")
  assert.equal(fileClock(192.7), "03:12")
  assert.equal(fileClock(3725), "1:02:05")
  const channels = [channel(600, "CQ DE K1ABC K1ABC K", 180, ["K1ABC"])]
  // The second K1ABC starts at index 12.
  assert.equal(spotFileSeconds(spot("K1ABC", 600), channels), 180 + 12 * 0.3)
  const [row] = withFileTimes([spot("K1ABC", 600)], channels)
  assert.equal(row.timeUtc, "03:03")
  assert.equal(withFileTimes([spot("K1ABC", 900)], [])[0].timeUtc, "rec", "no timed copy")
})

const mark = (id: number, call: string, snrDb: number) => ({ id, call, doing: "" as const, snrDb })

test("station labels that would overlap stack, and the weakest is left out", () => {
  const width = 390
  const one = labelWidthPx(mark(0, "K1ABC", 0)) / width
  // Four labels on nearly the same spot: three rows, the weakest dropped.
  const crowded = [mark(1, "K1ABC", 10), mark(2, "N0CALL", 20), mark(3, "W1AMXY", 5), mark(4, "K8AXLR", 15)].map((m, i) => ({
    mark: m,
    left: 0.5 + i * 0.01,
  }))
  const placed = placeStationLabels(crowded, width)
  assert.deepEqual(
    placed.map((p) => p.mark.call).sort(),
    ["K1ABC", "K8AXLR", "N0CALL"],
  )
  assert.equal(new Set(placed.map((p) => p.row)).size, 3)
  // The followed station keeps its label even when it is the weakest.
  assert.ok(placeStationLabels(crowded, width, 3).some((p) => p.mark.call === "W1AMXY"))
  // Labels far enough apart share the first row.
  const spread = [mark(1, "K1ABC", 10), mark(2, "N0CALL", 20)].map((m, i) => ({ mark: m, left: 0.2 + i * (one + 0.05) }))
  assert.deepEqual(placeStationLabels(spread, width).map((p) => p.row), [0, 0])
})

test("the page offers a band only when there are several", () => {
  assert.deepEqual(bandChoices(null), [])
  assert.deepEqual(bandChoices({ bands: [{ centerKhz: 7030, shown: true }] }), [])
  const choices = bandChoices({
    bands: [
      { address: "rtl_tcp://127.0.0.1:1234", centerKhz: null, sliceKhz: 7030, state: "reconnecting" },
      { address: "127.0.0.1:7312", centerKhz: 14030, sampleRate: 192000, state: "running", shown: true },
      { address: "40 m", centerKhz: null },
    ],
  })
  assert.deepEqual(
    choices.map((band) => band.label),
    ["7030.0 kHz (reconnecting)", "14030.0 kHz, 192 kHz wide", "40 m"],
  )
  assert.deepEqual(choices.map((band) => band.shown), [false, true, false])
})
