// SPDX-License-Identifier: GPL-2.0-or-later

import assert from "node:assert/strict"
import { test } from "node:test"
import { fileName, filterRecordings, lengthText, recordingText, startText, type RecordingEntry } from "./recordings.ts"

const one: RecordingEntry = { id: "a", bytes: 4, file: "/home/op/pass.wav", kind: "audio", from: "FathomSatellite", start_ms: Date.UTC(2026, 0, 31, 14, 5), seconds: 754, freq_hz: 145_990_000, mode: "FM", note: "ISS" }
const two: RecordingEntry = { id: "b", bytes: null, file: "C:\\Radio\\band.sigmf-data", kind: "iq", from: "FathomSDR", start_ms: 0, seconds: 0 }

test("a recording is told in one line", () => {
  assert.equal(recordingText(one), "145.990 MHz · FM · Audio · 13 min · FathomSatellite")
  assert.equal(recordingText(two), "I/Q · FathomSDR")
  assert.equal(startText(one.start_ms), "2026-01-31 14:05 UTC")
  assert.equal(startText(0), "Time not known")
  assert.deepEqual([12, 59.6, 3600, 7500].map(lengthText), ["12 s", "1 min", "1 h", "2 h 5 min"])
  assert.equal(fileName(two.file), "band.sigmf-data")
})

test("every word that is typed has to fit", () => {
  assert.deepEqual(filterRecordings([one, two], "iss 145"), [one])
  assert.deepEqual(filterRecordings([one, two], "BAND"), [two])
  assert.deepEqual(filterRecordings([one, two], "iss sdr"), [])
  assert.equal(filterRecordings([one, two], " ").length, 2)
})
