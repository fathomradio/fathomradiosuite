import assert from "node:assert/strict"
import { test } from "node:test"
import { readWavInfo } from "./src/recorder.ts"
import { readKeep, readListenerClips, RecentAudio, recentRows, type RecentTune } from "./src/recent.ts"

const forty: RecentTune = { dialKhz: 7030, pitchHz: 600, sideband: "cw", dialReference: "zero" }
const twenty = { ...forty, dialKhz: 14030 }
const second = (value: number, stereo = false) => new Float32Array(stereo ? 2000 : 1000).map((_, n) => (stereo && n % 2 ? -value : value))

test("only the last minutes are kept", () => {
  const recent = new RecentAudio(1000, false, false, 2)
  for (let n = 0; n < 200; n += 1) recent.push(second(n / 1000), forty, n * 1000)
  assert.equal(recent.seconds, 120)
  const [clip] = recent.clips(30)
  assert.equal(clip.seconds, 30)
  assert.equal(clip.startMs, 199_000 - 30_000)
  assert.equal(readWavInfo(clip.wav)?.seconds, 30)
  assert.equal(recent.clips(9999)[0].seconds, 120)
  recent.keep(0)
  assert.equal(recent.seconds, 0)
  recent.push(second(1), forty)
  assert.deepEqual(recent.clips(10), [])
})

test("a retune splits the audio, and each part keeps its dial and time", () => {
  const recent = new RecentAudio(1000, false, false, 5)
  for (let n = 1; n <= 10; n += 1) recent.push(second(0.1), n <= 6 ? forty : twenty, n * 1000)
  const clips = recent.clips(8)
  assert.deepEqual(clips.map((c) => [c.tune.dialKhz, c.seconds, c.startMs]), [[7030, 4, 2000], [14030, 4, 6000]])
})

test("I/Q stays interleaved and a swapped input is put right", () => {
  const recent = new RecentAudio(1000, true, true, 2)
  recent.push(second(0.5, true), forty, 1000)
  const [clip] = recent.clips(1)
  const info = readWavInfo(clip.wav)
  assert.deepEqual([info?.channels, info?.seconds, info?.tags.CHAN], [2, 1, "I/Q"])
  const tail = new DataView(clip.wav.buffer, clip.wav.length - 6)
  assert.ok(tail.getInt8(2) < 0 && tail.getInt8(5) > 0)
})

test("rows carry the time and frequency on the air", () => {
  const recent = new RecentAudio(1000, false, false, 2)
  for (let n = 1; n <= 5; n += 1) recent.push(second(0.1), forty, n * 1000)
  const [clip] = recent.clips(5)
  const channel = (id: number, hz: number, text: string, at: number, calls: string[]) =>
    ({ id, frequencyHz: hz, wpm: 20, snrDb: 9, text, callsigns: calls, chars: [{ ch: "C", timeSec: at }] })
  const spot = { callsign: "K1ABC", frequencyKhz: 7030.1, frequencyHz: 700, wpm: 20, snrDb: 9, timeUtc: "0000", text: "", confirmed: true }
  const rows = recentRows(clip, [channel(1, 700, "DE K1ABC", 3, ["K1ABC"]), channel(2, 400, "CQ", 1, []), channel(3, 900, " ", 0, [])], [spot], (hz) => 7_030_000 + hz - 600)
  assert.deepEqual(rows.map((r) => [r.atMs, r.rfHz, r.calls, r.confirmed]), [[1000, 7_029_800, [], false], [3000, 7_030_100, ["K1ABC"], true]])
  // Another filter is set at the place in the audio, not at the one on the air.
  assert.deepEqual(rows.map((r) => r.offsetHz), [400, 700])
})

test("the saved length is one of the choices", () => {
  assert.deepEqual([null, "0", "5", "7", "x"].map(readKeep), [2, 0, 5, 2, 2])
})

test("a listener's clips are read back from one body", () => {
  const clip = (startMs: number, bytes: number) => ({ startMs, seconds: 1, iq: false, sampleRate: 8000, bytes, tune: { dialKhz: 7030, pitchHz: 600, sideband: "cw", dialReference: "carrier" } })
  const head = new TextEncoder().encode(JSON.stringify({ iqBalance: true, clips: [clip(1000, 3), clip(2000, 2)] }) + "\n")
  // 10 is a line feed: it must not be taken for the end of the first line.
  const body = new Uint8Array([...head, 10, 2, 3, 4, 10])
  const { clips, iqBalance } = readListenerClips(body)
  assert.equal(iqBalance, true)
  assert.deepEqual(clips.map((c) => [c.startMs, [...c.wav]]), [[1000, [10, 2, 3]], [2000, [4, 10]]])
  assert.throws(() => readListenerClips(body.subarray(0, body.length - 1)), /cut short/)
  assert.throws(() => readListenerClips(new Uint8Array([1, 2])), /could not be read/)
})
