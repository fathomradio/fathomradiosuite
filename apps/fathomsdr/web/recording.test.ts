import assert from "node:assert/strict"
import { test } from "node:test"
import {
  COLUMNS, dragged, elapsed, fftSize, gripAt, keyTuned, kHz, levels, lineSamples, LINES, overloadSamples, pairFiles, parseKHz, passband, runs, segmentAt, ticks, timePage, utcAt,
  zoomed, type Info,
} from "./recording.ts"

const info: Info = {
  rate: 48000, format: "cu8", sampleBytes: 2,
  segments: [
    { start: 0, centerHz: 7074000, utcMs: Date.UTC(2026, 0, 1), gainDb: 20, lost: false },
    { start: 96000, centerHz: 7100000, utcMs: null, gainDb: 20, lost: true },
  ],
}
const all = { low: -24000, high: 24000, from: 0, to: 960000 }

test("a sample belongs to the capture it falls in", () => {
  assert.equal(segmentAt(info, 0).centerHz, 7074000)
  assert.equal(segmentAt(info, 95999).centerHz, 7074000)
  assert.equal(segmentAt(info, 96000).centerHz, 7100000)
  assert.equal(utcAt(info, 48000), "2026-01-01 00:00:01Z")
  assert.equal(utcAt(info, 96000), null)
})

test("zooming keeps inside the capture", () => {
  assert.deepEqual(zoomed(all, 48000, 2, 0), { ...all, low: -12000, high: 12000 })
  assert.deepEqual(zoomed(all, 48000, 4, 23000), { ...all, low: 12000, high: 24000 })
  assert.deepEqual(zoomed({ ...all, low: 12000 }, 48000, 0.01, 0), all)
  const tight = zoomed(all, 48000, 1e9, 0)
  assert.ok(Math.abs(tight.high - tight.low - 48000 / 1024) < 1e-9)
})

test("a time page holds the sample and ends with the recording", () => {
  assert.deepEqual(timePage(all, 48000, 960000, 500000, 0), all)
  assert.deepEqual(timePage(all, 48000, 960000, 500000, 60), all)
  assert.deepEqual(timePage(all, 48000, 960000, 500000, 7), { ...all, from: 336000, to: 672000 })
  assert.deepEqual(timePage(all, 48000, 960000, 960000, 7), { ...all, from: 672000, to: 960000 })
})

test("lines use enough samples for the zoom and stay in the recording", () => {
  assert.equal(fftSize(48000, all), COLUMNS)
  assert.equal(fftSize(48000, { ...all, low: 0, high: 3000 }), 16384)
  assert.equal(fftSize(2400000, { ...all, low: 0, high: 2400 }), 65536)
  assert.deepEqual(lineSamples(all, 0, 1024, 960000), [0, 2400])
  assert.deepEqual(lineSamples(all, LINES - 1, 1024, 960000), [957600, 960000])
  assert.deepEqual(lineSamples({ ...all, to: 48000 }, 1, 1024, 48000), [120, 1144])
  assert.deepEqual(lineSamples({ ...all, to: 500 }, 9, 1024, 500), [0, 500])
  assert.deepEqual(lineSamples({ ...all, to: 48000 }, LINES - 1, 4096, 48000), [43904, 48000])
})

test("overload is looked for in every sample when there are not too many", () => {
  const all = { low: 0, high: 1, from: 0, to: 960000 }
  assert.deepEqual(overloadSamples(all, 0, 960000), [0, 2400, true])
  assert.deepEqual(overloadSamples(all, LINES - 1, 960000), [957600, 960000, true])
  assert.deepEqual(overloadSamples({ ...all, to: 4e8 }, 1, 4e8), [1e6, 1e6 + 65536, false])
  assert.deepEqual(runs([true, true, false, false, true]), [[0, 2], [4, 5]])
  assert.deepEqual(runs([false]), [])
})

test("levels sit around the noise and reach a strong signal", () => {
  const line = new Float32Array(7000).fill(-90)
  assert.deepEqual(levels([line]), [-95, -60])
  line.fill(-20, 0, 700)
  assert.deepEqual(levels([line]), [-95, -20])
  assert.deepEqual(levels([new Float32Array(100).fill(-200)]), [-120, -60])
})

test("a passband is on the right side of the dial", () => {
  assert.deepEqual(passband({ dialHz: 7000000, widthHz: 3000, mode: "usb" }), [7000000, 7003000])
  assert.deepEqual(passband({ dialHz: 7000000, widthHz: 3000, mode: "lsb" }), [6997000, 7000000])
  assert.deepEqual(passband({ dialHz: 7000000, widthHz: 500, mode: "cw" }), [6999750, 7000250])
})

test("frequencies and times are read and written plainly", () => {
  assert.deepEqual(ticks(7088000, 7112000, 6), [7090000, 7095000, 7100000, 7105000, 7110000])
  assert.deepEqual([kHz(7106000), kHz(7030300), kHz(7030001)], ["7106", "7030.3", "7030.001"])
  assert.deepEqual([parseKHz("7030.3"), parseKHz(" 7030,3 "), parseKHz(""), parseKHz("x"), parseKHz("-1")], [7030300, 7030300, null, null, null])
  assert.deepEqual([elapsed(0, 48000), elapsed(48000 * 61.5, 48000), elapsed(48000 * 3725, 48000)], ["0:00.0", "1:01.5", "1:02:05.0"])
})

test("a recording needs both of its files", () => {
  const f = (name: string) => ({ name })
  assert.deepEqual(pairFiles([f("a.WAV")]), { wave: f("a.WAV") })
  assert.ok("error" in pairFiles([f("a.wav"), f("b.wav")]))
  assert.deepEqual(pairFiles([f("a.sigmf-data"), f("a.sigmf-meta")]), { meta: f("a.sigmf-meta"), data: f("a.sigmf-data") })
  for (const bad of [[], [f("a.sigmf-meta")], [f("a.sigmf-data")], [f("a.sigmf-meta"), f("b.sigmf-data")], [f("a.sigmf-meta"), f("b.sigmf-meta")]]) {
    assert.ok("error" in pairFiles(bad))
  }
})

test("the passband of the chosen receiver is taken by its edges and its middle", () => {
  const usb = { dialHz: 7_200_000, widthHz: 2700, mode: "usb" as const }
  const am = { dialHz: 7_200_000, widthHz: 6000, mode: "am" as const }
  assert.deepEqual([7_199_000, 7_200_010, 7_201_500, 7_202_680, 7_204_000].map(hz => gripAt(usb, hz, 50)), [null, "dial", "dial", "high", null])
  assert.deepEqual([7_197_000, 7_199_000, 7_203_020].map(hz => gripAt(am, hz, 50)), ["low", "dial", "high"])
  // Broadcast FM has one width.
  assert.equal(gripAt({ dialHz: 98_000_000, widthHz: 200_000, mode: "wfm" }, 98_100_000, 500), "dial")
  assert.deepEqual(dragged(usb, "high", 7_202_700, 7_202_400), { dialHz: 7_200_000, widthHz: 2400 })
  assert.deepEqual(dragged(am, "low", 7_197_000, 7_196_000), { dialHz: 7_200_000, widthHz: 8000 })
  assert.deepEqual(dragged({ ...usb, mode: "lsb" }, "low", 7_197_300, 7_197_000), { dialHz: 7_200_000, widthHz: 3000 })
  assert.equal(dragged(am, "high", 7_203_000, 7_100_000).widthHz, 100)
  assert.deepEqual(dragged(usb, "dial", 7_201_000, 7_203_503), { dialHz: 7_202_500, widthHz: 2700 })
})

test("keys tune in steps that suit the mode", () => {
  const cw = { dialHz: 7_030_004, widthHz: 500, mode: "cw" as const }
  assert.equal(keyTuned(cw, "ArrowRight", false), 7_030_010)
  assert.equal(keyTuned(cw, "ArrowDown", true), 7_029_910)
  assert.equal(keyTuned({ dialHz: 98_100_000, widthHz: 200_000, mode: "wfm" }, "ArrowUp", false), 98_200_000)
  assert.equal(keyTuned(cw, "a", false), null)
  assert.equal(keyTuned({ dialHz: 1_000_000, widthHz: 10_000, mode: "ams" }, "ArrowUp", false), 1_001_000)
})
