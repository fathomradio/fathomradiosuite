import { test } from "node:test"
import assert from "node:assert/strict"
import {
  Recorder,
  dialFromName,
  dialFromTags,
  formatClock,
  isIqTagged,
  isIqWavName,
  readWavInfo,
  recordingName,
  toInt16,
  toInt24,
  wavHeader,
} from "./src/recorder.ts"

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

test("a 16-bit stereo recording still writes plain PCM after its tags", async () => {
  const rec = new Recorder(48_000, 2, new Date(0), 16)
  assert.ok(rec.push(new Float32Array([0.5, -0.5, 1.5, 0])))
  assert.equal(rec.seconds, 2 / 48_000)
  const bytes = new Uint8Array(await rec.toBlob().arrayBuffer())
  const view = new DataView(bytes.buffer)
  assert.equal(String.fromCharCode(...bytes.slice(0, 4)), "RIFF")
  assert.equal(view.getUint32(4, true), bytes.length - 8, "RIFF size")
  assert.equal(view.getUint16(22, true), 2, "channels")
  assert.equal(view.getUint32(24, true), 48_000)
  const data = bytes.length - 8
  assert.equal(String.fromCharCode(...bytes.slice(data - 8, data - 4)), "data")
  assert.equal(view.getUint32(data - 4, true), 8, "data bytes")
  assert.deepEqual([view.getInt16(data, true), view.getInt16(data + 2, true), view.getInt16(data + 4, true)], [16384, -16383, 32767])
})

test("recordings are 24-bit by default and carry their station tags", async () => {
  const at = new Date(Date.UTC(2026, 11, 6, 6, 12, 30))
  const rec = new Recorder(96_000, 2, at)
  assert.equal(rec.bits, 24)
  assert.ok(rec.push(new Float32Array([0.5, -0.5, 0.25, 0])))
  assert.equal(rec.seconds, 2 / 96_000)
  const bytes = new Uint8Array(await rec.toBlob({ call: "k1tj", qth: "FN42", qrgKhz: 7025.5 }).arrayBuffer())
  const info = readWavInfo(bytes)
  assert.ok(info)
  assert.equal(info.sampleRate, 96_000)
  assert.equal(info.channels, 2)
  assert.equal(info.bits, 24)
  assert.equal(info.seconds, 2 / 96_000)
  assert.deepEqual(info.tags, {
    ISFT: "Fathom",
    ICRD: "2026-12-06T06:12:30Z",
    CALL: "K1AXTJ",
    QTH: "FN42",
    QRG: "7025.500",
    CHAN: "I/Q",
  })
  assert.equal(dialFromTags(info), 7025.5)
  assert.ok(isIqTagged(info), "a renamed I/Q file is still I/Q")
  const view = new DataView(bytes.buffer)
  assert.equal(view.getUint16(34, true), 24, "bits per sample")
  assert.equal(view.getUint16(32, true), 6, "block align")
  const data = bytes.length - 12
  // 0.5 of full scale is 0x400000 in 24 bits.
  assert.deepEqual(Array.from(bytes.slice(data, data + 3)), [0x00, 0x00, 0x40])
})

test("untagged and cut-short files still read", () => {
  const plain = new Uint8Array(44 + 40)
  plain.set(wavHeader(8000, 1, 40))
  const info = readWavInfo(plain)
  assert.equal(info?.seconds, 20 / 8000)
  assert.deepEqual(info?.tags, {})
  assert.equal(dialFromTags(info), null)
  assert.ok(!isIqTagged(info))
  // Only the head was read: the length comes from the file size.
  const head = plain.slice(0, 44)
  assert.equal(readWavInfo(head, 44 + 20)?.seconds, 10 / 8000)
  assert.equal(readWavInfo(new Uint8Array([1, 2, 3])), null)
  assert.deepEqual(Array.from(toInt24(new Float32Array([-2, 2]))), [0x01, 0x00, 0x80, 0xff, 0xff, 0x7f])
})

test("header sizes and clipping", () => {
  const view = new DataView(wavHeader(8000, 1, 100).buffer)
  assert.equal(view.getUint32(4, true), 136)
  assert.equal(view.getUint32(28, true), 16000)
  assert.deepEqual(Array.from(toInt16(new Float32Array([-2, 0, 2]))), [-32767, 0, 32767])
  assert.equal(formatClock(75.9), "1:15")
})
