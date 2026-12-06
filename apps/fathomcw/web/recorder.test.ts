import { test } from "node:test"
import assert from "node:assert/strict"
import { Recorder, dialFromName, formatClock, isIqWavName, recordingName, toInt16, wavHeader } from "./src/recorder.ts"

test("recordings are named with the UTC time, the dial, and I/Q", () => {
  const at = new Date(Date.UTC(2026, 11, 6, 6, 12, 30))
  assert.equal(recordingName(at, 7025, false), "fathom-20261206-0612Z-7025.000kHz.wav")
  assert.equal(recordingName(at, 14025.5, true), "fathom-20261206-0612Z-14025.500kHz-iq.wav")
  assert.equal(recordingName(at, Number.NaN, false), "fathom-20261206-0612Z.wav")
})

test("the dial comes back from our names and from SDR programs", () => {
  assert.equal(dialFromName("fathom-20261206-0612Z-7025.000kHz.wav"), 7025)
  assert.equal(dialFromName("fathom-20261206-0612Z-14025.500kHz-iq.wav"), 14025.5)
  assert.equal(dialFromName("HDSDR_20231201_123456Z_7025kHz_RF.wav"), 7025)
  assert.equal(dialFromName("SDRSharp_20231201_123456Z_7025000Hz_IQ.wav"), 7025)
  assert.equal(dialFromName("pileup.wav"), null)
  assert.equal(dialFromName("cw-20wpm-600hz.wav"), null, "a tone is not a dial")
})

test("I/Q WAVs are recognised by name", () => {
  for (const name of ["fathom-20261206-0612Z-7025.000kHz-iq.wav", "HDSDR_x_7025kHz_RF.wav", "SDRSharp_x_IQ.wav", "x_baseband.wav"])
    assert.ok(isIqWavName(name), name)
  for (const name of ["fathom-20261206-0612Z-7025.000kHz.wav", "rfi.wav", "iq.cf32"]) assert.ok(!isIqWavName(name), name)
})

test("a stereo recording is a valid 16-bit WAV", async () => {
  const rec = new Recorder(48_000, 2, new Date(0))
  assert.ok(rec.push(new Float32Array([0.5, -0.5, 1.5, 0])))
  assert.equal(rec.seconds, 2 / 48_000)
  const bytes = new Uint8Array(await rec.toBlob().arrayBuffer())
  const view = new DataView(bytes.buffer)
  assert.equal(String.fromCharCode(...bytes.slice(0, 4)), "RIFF")
  assert.equal(view.getUint16(22, true), 2, "channels")
  assert.equal(view.getUint32(24, true), 48_000)
  assert.equal(view.getUint32(40, true), 8, "data bytes")
  assert.equal(bytes.length, 44 + 8)
  assert.deepEqual([view.getInt16(44, true), view.getInt16(46, true), view.getInt16(48, true)], [16384, -16383, 32767])
})

test("header sizes and clipping", () => {
  const view = new DataView(wavHeader(8000, 1, 100).buffer)
  assert.equal(view.getUint32(4, true), 136)
  assert.equal(view.getUint32(28, true), 16000)
  assert.deepEqual(Array.from(toInt16(new Float32Array([-2, 0, 2]))), [-32767, 0, 32767])
  assert.equal(formatClock(75.9), "1:15")
})
