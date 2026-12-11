import assert from "node:assert/strict"
import test from "node:test"
import { asFloat32, defaultNativeInput, nativeRateFor, nativeRatesFor, type NativeInput } from "./src/native-inputs.ts"
// @ts-expect-error plain JS worklet module
import { FEED_HOLD_SEC, FEED_MAX_SEC, FeedQueue } from "./src/feed-worklet.js"

function card(over: Partial<NativeInput>): NativeInput {
  return { deviceId: "native:x", label: "X", rates: [], defaultRate: null, maxChannels: 2, isDefault: false, ...over }
}

test("the system default card is chosen when nothing usable is saved", () => {
  const usb = card({ deviceId: "native:usb" })
  const system = card({ deviceId: "native:default", isDefault: true })
  assert.equal(defaultNativeInput([usb, system]), "native:default")
  assert.equal(defaultNativeInput([usb]), "native:usb")
  assert.equal(defaultNativeInput([]), "")
})

test("the rate menu shows the card's own rates, or the usual SDR rates when it cannot say", () => {
  assert.deepEqual(nativeRatesFor(card({ rates: [48000] })), [48000])
  assert.deepEqual(nativeRatesFor(card({ rates: [] })), [48000, 96000, 192000])
  assert.deepEqual(nativeRatesFor(undefined), [48000, 96000, 192000])
})

test("a rate the card lacks falls back to the rate the system runs it at", () => {
  // Windows shared mode: the card runs at the rate set in Sound settings, here 96 kHz.
  const windows = card({ rates: [96000], defaultRate: 96000 })
  assert.equal(nativeRateFor(windows, 192000), 96000)
  const sdr = card({ rates: [48000, 96000, 192000], defaultRate: 48000 })
  assert.equal(nativeRateFor(sdr, 192000), 192000)
  assert.equal(nativeRateFor(sdr, 44100), 48000)
  // ALSA cannot list rates, so any of the usual ones is tried as asked.
  assert.equal(nativeRateFor(card({}), 96000), 96000)
})

test("shell audio arrives as little-endian floats", () => {
  const floats = new Float32Array([0.5, -0.25])
  assert.deepEqual(Array.from(asFloat32(floats.buffer.slice(0)) ?? []), [0.5, -0.25])
  assert.deepEqual(Array.from(asFloat32(new Uint8Array(floats.buffer)) ?? []), [0.5, -0.25])
  assert.equal(asFloat32(new Uint8Array(3)), null)
  assert.equal(asFloat32("nope"), null)
})

/** A 700 Hz tone at `rate`, in 20 ms blocks. */
function blocks(rate: number, seconds: number): Float32Array[] {
  const size = rate / 50
  const out: Float32Array[] = []
  for (let start = 0; start < rate * seconds; start += size) {
    const block = new Float32Array(size)
    for (let n = 0; n < size; n += 1) block[n] = Math.sin((2 * Math.PI * 700 * (start + n)) / rate)
    out.push(block)
  }
  return out
}

test("Listen's player resamples a 192 kHz card to the context rate without gaps", () => {
  const queue = new FeedQueue(192000, 48000)
  const played: number[] = []
  const quantum = new Float32Array(128)
  // Each 20 ms block is followed by 20 ms of output (7.5 quanta of 128 at 48 kHz).
  let owed = 0
  for (const block of blocks(192000, 1)) {
    queue.push(block)
    owed += 48000 / 50
    while (owed >= 128) {
      queue.fill(quantum)
      played.push(...quantum)
      owed -= 128
    }
  }
  // After the hold, the output is a steady 700 Hz tone at full level.
  const steady = played.slice(Math.ceil(48000 * FEED_HOLD_SEC) + 256)
  const crossings = steady.filter((_, n) => n > 0 && steady[n - 1] < 0 && steady[n] >= 0).length
  const hz = crossings / (steady.length / 48000)
  assert.ok(Math.abs(hz - 700) < 10, `tone ${hz} Hz`)
  const quiet = steady.filter((x) => x === 0).length
  assert.ok(quiet < steady.length * 0.01, `${quiet} silent samples`)
  const peak = Math.max(...steady.map(Math.abs))
  assert.ok(peak > 0.95 && peak <= 1.0001)
})

test("Listen's player drops a backlog so it stays close to live", () => {
  const queue = new FeedQueue(48000, 48000)
  for (const block of blocks(48000, 1)) queue.push(block)
  assert.ok(queue.queued <= FEED_MAX_SEC * 48000)
  assert.ok(queue.queued >= FEED_HOLD_SEC * 48000 - 1)
  const out = new Float32Array(128)
  queue.fill(out)
  assert.ok(out.some((x) => x !== 0))
})

test("Listen's player goes quiet when the card stops, then waits for the hold", () => {
  const queue = new FeedQueue(48000, 48000)
  queue.push(new Float32Array(100).fill(0.5))
  const out = new Float32Array(128)
  queue.fill(out)
  assert.ok(out.every((x) => x === 0), "too little to start")
  for (const block of blocks(48000, 0.1)) queue.push(block)
  queue.fill(out)
  assert.ok(out.some((x) => x !== 0))
})
