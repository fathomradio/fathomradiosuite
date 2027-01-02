import assert from "node:assert/strict"
import { test } from "node:test"
import { fileText, NO_DIGITAL, parcelName, signalText, takeDigital, type DigitalFile, type DigitalSignal } from "./digital.ts"

const signal: DigitalSignal = { type: "digital_signal", call: "N0CALL", robustness: "B", wide: false, points: 16, snr_db: 23.6, off_hz: 40.2, good: true, audio: false }
const file: DigitalFile = { type: "digital_file", file: 7, name: "cq.jpg", parts: 12, of: 40, whole: false, over: false, at_ms: 0, image: null, text: null, why: null }

test("the signal and the file are told in one line each", () => {
  assert.equal(signalText(signal), "N0CALL · mode B, 16 points, 2.3 kHz · 24 dB · 40 Hz high")
  assert.equal(signalText({ ...signal, call: "", good: false, off_hz: 0 }), "Callsign not received yet · mode B, 16 points, 2.3 kHz · 24 dB · too weak for the data")
  assert.equal(fileText(file), "cq.jpg: 12 of 40 parts")
  assert.equal(fileText({ ...file, over: true }), "cq.jpg: incomplete, 12 of 40 parts")
  assert.equal(fileText({ ...file, name: "file.bin", of: null, parts: 1 }), "File without a name yet: 1 part")
  assert.equal(fileText({ ...file, whole: true, over: true }), "cq.jpg: complete")
})

test("the file stays when its signal is gone", () => {
  const all = [signal, file].reduce(takeDigital, NO_DIGITAL)
  assert.deepEqual(all, { signal, file })
  assert.deepEqual(takeDigital(all, { type: "digital_lost" }), { signal: null, file })
})

test("a file is named after the station and the time", () => {
  assert.equal(parcelName("n0call/p", Date.UTC(2027, 0, 1, 15, 30)), "N0CALL-P-20270101T1530.jpg")
})
