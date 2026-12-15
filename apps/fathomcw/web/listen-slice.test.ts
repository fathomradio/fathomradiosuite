import { test } from "node:test"
import assert from "node:assert/strict"
import { ListenSlice, SLICE_MAX_HZ, SLICE_MIN_HZ, clampSliceWidth, decimatorTaps, sliceDecimation } from "./src/listen-slice.ts"

const RATE = 192000

/** Interleaved I/Q for a carrier `offsetHz` from the dial (negative is below it). */
function carrier(offsetHz: number, seconds: number, rate = RATE, amplitude = 0.5, swap = false): Float32Array {
  const frames = new Float32Array(Math.round(rate * seconds) * 2)
  for (let n = 0; n < frames.length / 2; n += 1) {
    const phase = (2 * Math.PI * offsetHz * n) / rate
    const i = amplitude * Math.cos(phase)
    const q = amplitude * Math.sin(phase)
    frames[2 * n] = swap ? q : i
    frames[2 * n + 1] = swap ? i : q
  }
  return frames
}

/** Amplitude of `hz` in `audio` (Goertzel), skipping the first `skip` seconds while filters settle. */
function level(audio: Float32Array, rate: number, hz: number, skip = 0.1): number {
  const from = Math.round(rate * skip)
  const n = audio.length - from
  const w = (2 * Math.PI * hz) / rate
  let re = 0
  let im = 0
  for (let k = 0; k < n; k += 1) {
    re += audio[from + k] * Math.cos(w * k)
    im -= audio[from + k] * Math.sin(w * k)
  }
  return (2 * Math.hypot(re, im)) / n
}

function rms(audio: Float32Array, rate: number, skip = 0.1): number {
  const from = Math.round(rate * skip)
  let sum = 0
  for (let k = from; k < audio.length; k += 1) sum += audio[k] * audio[k]
  return Math.sqrt(sum / Math.max(1, audio.length - from))
}

const db = (ratio: number) => 20 * Math.log10(ratio)

test("decimates to about 24 kHz with a whole factor", () => {
  assert.equal(sliceDecimation(192000), 8)
  assert.equal(sliceDecimation(96000), 4)
  assert.equal(sliceDecimation(48000), 2)
  assert.equal(sliceDecimation(44100), 2)
  assert.equal(sliceDecimation(24000), 1)
  assert.equal(new ListenSlice(192000).outputRate, 24000)
})

test("decimator taps are odd, symmetric and sum to one", () => {
  const taps = decimatorTaps(192000, 8)
  assert.equal(taps.length % 2, 1)
  const sum = taps.reduce((a, b) => a + b, 0)
  assert.ok(Math.abs(sum - 1) < 1e-12)
  for (let k = 0; k < taps.length; k += 1) assert.ok(Math.abs(taps[k] - taps[taps.length - 1 - k]) < 1e-15)
  assert.deepEqual([...decimatorTaps(24000, 1)], [1])
})

test("slice widths are clamped to the slider range", () => {
  assert.equal(clampSliceWidth(10), SLICE_MIN_HZ)
  assert.equal(clampSliceWidth(99999), SLICE_MAX_HZ)
  assert.equal(clampSliceWidth(321.4), 321)
  assert.equal(clampSliceWidth(Number.NaN), 500)
})

test("a station in the slice plays at the pitch, at its own level", () => {
  const slice = new ListenSlice(RATE)
  slice.set(15000, 500, 600, false)
  const audio = slice.push(carrier(15000, 0.5))
  assert.ok(Math.abs(level(audio, slice.outputRate, 600) - 0.5) < 0.02, `level ${level(audio, slice.outputRate, 600)}`)
})

test("higher in the band sounds higher, and below the slice centre sounds lower", () => {
  const slice = new ListenSlice(RATE)
  slice.set(-8000, 500, 600, false)
  const above = slice.push(carrier(-7850, 0.5))
  assert.ok(level(above, slice.outputRate, 750) > 0.3)
  assert.ok(level(above, slice.outputRate, 450) < 0.01)
  const other = new ListenSlice(RATE)
  other.set(-8000, 500, 600, false)
  const below = other.push(carrier(-8150, 0.5))
  assert.ok(level(below, other.outputRate, 450) > 0.3)
  assert.ok(level(below, other.outputRate, 750) < 0.01)
})

test("a station outside the slice is cut", () => {
  const near = new ListenSlice(RATE)
  near.set(15000, 500, 600, false)
  const reference = rms(near.push(carrier(15000, 0.5)), near.outputRate)
  const beside = new ListenSlice(RATE)
  beside.set(15000, 500, 600, false)
  const next = rms(beside.push(carrier(16000, 0.5)), beside.outputRate)
  assert.ok(db(reference / next) > 40, `1 kHz away is only ${db(reference / next).toFixed(1)} dB down`)
  // 30 kHz away lands near 6 kHz after decimation, if the decimator lets it through.
  const far = new ListenSlice(RATE)
  far.set(15000, 500, 600, false)
  const alias = rms(far.push(carrier(45000, 0.5)), far.outputRate)
  assert.ok(db(reference / alias) > 60, `30 kHz away is only ${db(reference / alias).toFixed(1)} dB down`)
})

test("the mirror image of the slice is not heard", () => {
  const slice = new ListenSlice(RATE)
  slice.set(15000, 500, 600, false)
  const reference = rms(slice.push(carrier(15000, 0.5)), slice.outputRate)
  const mirror = new ListenSlice(RATE)
  mirror.set(15000, 500, 600, false)
  const heard = rms(mirror.push(carrier(-15000, 0.5)), mirror.outputRate)
  assert.ok(db(reference / heard) > 60)
})

test("swap reads the channels the other way round", () => {
  const slice = new ListenSlice(RATE)
  slice.set(15000, 500, 600, true)
  const audio = slice.push(carrier(15000, 0.5, RATE, 0.5, true))
  assert.ok(level(audio, slice.outputRate, 600) > 0.45)
})

test("the centre line (DC) is removed", () => {
  const slice = new ListenSlice(RATE)
  slice.set(0, 500, 600, false)
  const frames = new Float32Array(RATE)
  frames.fill(0.3)
  const audio = slice.push(frames)
  assert.ok(rms(audio, slice.outputRate, 0.4) < 0.003)
})

test("blocks of any size give the same audio as one long block", () => {
  const input = carrier(4321, 0.3, 48000)
  const whole = new ListenSlice(48000)
  whole.set(4300, 300, 700, false)
  const expected = whole.push(input)
  const pieces = new ListenSlice(48000)
  pieces.set(4300, 300, 700, false)
  const parts: number[] = []
  let at = 0
  const sizes = [1, 7, 128, 1000, 3, 2048]
  for (let k = 0; at < input.length / 2; k += 1) {
    const take = Math.min(sizes[k % sizes.length], input.length / 2 - at)
    parts.push(...pieces.push(input.subarray(at * 2, (at + take) * 2)))
    at += take
  }
  assert.equal(parts.length, expected.length)
  for (let k = 0; k < parts.length; k += 1) assert.ok(Math.abs(parts[k] - expected[k]) < 1e-6)
})

test("moving the slice keeps the audio continuous", () => {
  const slice = new ListenSlice(RATE)
  slice.set(15000, 500, 600, false)
  const first = slice.push(carrier(15000, 0.2))
  slice.set(15100, 500, 600, false)
  const second = slice.push(carrier(15000, 0.2))
  const jump = Math.abs(second[0] - first[first.length - 1])
  // One output step of a 0.5 tone at 600 Hz and 24 kHz is at most about 0.08.
  assert.ok(jump < 0.1, `jump ${jump}`)
})

/** Receiver audio: a real tone at `hz`. */
function tone(hz: number, seconds: number, rate = 48000, amplitude = 0.5): Float32Array {
  const out = new Float32Array(Math.round(rate * seconds))
  for (let n = 0; n < out.length; n += 1) out[n] = amplitude * Math.sin((2 * Math.PI * hz * n) / rate)
  return out
}

test("receiver audio: a station in the slice plays at the pitch", () => {
  const slice = new ListenSlice(48000, 1)
  slice.set(1400, 300, 600, false)
  const audio = slice.push(tone(1400, 0.5))
  // Same level as the tone, as receiver audio Listen has always played it.
  assert.ok(Math.abs(level(audio, slice.outputRate, 600) - 0.5) < 0.03, `level ${level(audio, slice.outputRate, 600)}`)
  assert.ok(level(audio, slice.outputRate, 600 + 2 * 1400) < 0.005)
})

test("receiver audio: a station beside the slice is cut, at 192 kHz too", () => {
  for (const rate of [48000, 192000]) {
    const inSlice = new ListenSlice(rate, 1)
    inSlice.set(1400, 300, 600, false)
    const reference = rms(inSlice.push(tone(1400, 0.5, rate)), inSlice.outputRate)
    const beside = new ListenSlice(rate, 1)
    beside.set(1400, 300, 600, false)
    const next = rms(beside.push(tone(2000, 0.5, rate)), beside.outputRate)
    assert.ok(db(reference / next) > 40, `${rate}: 600 Hz away is only ${db(reference / next).toFixed(1)} dB down`)
  }
})

test("receiver audio: higher audio sounds higher", () => {
  const slice = new ListenSlice(48000, 1)
  slice.set(1400, 500, 600, false)
  const audio = slice.push(tone(1500, 0.5))
  assert.ok(level(audio, slice.outputRate, 700) > 0.4)
  assert.ok(level(audio, slice.outputRate, 500) < 0.005)
})
