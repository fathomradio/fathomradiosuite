import assert from "node:assert/strict"
import { test } from "node:test"

import { columns, airText, airTicks, dialFor, guides, limited, onAir, onGpu, Pace, sideOf, smoothColumns, SPEEDS, ticks } from "./raster.ts"

const line = (levels: number[]) => ({ levels, hz_per_bin: 10, db_min: 0, db_max: 60 })

test("a narrow signal survives when many bins share a column", () => {
  const levels = Array.from({ length: 300 }, (_, n) => (n === 123 ? 200 : 5))
  assert.equal(columns(line(levels), 3000, 30)[12], 200)
  const wide = columns(line(levels), 3000, 900)
  assert.deepEqual([...wide.keys()].filter((x) => wide[x] === 200), [369, 370, 371])
})

test("what the audio does not reach is dark", () => {
  assert.deepEqual([...columns(line([9, 9]), 40, 4)], [9, 9, 0, 0])
})

test("the scale stays readable at any width", () => {
  assert.deepEqual(ticks(3000, 900), [200, 400, 600, 800, 1000, 1200, 1400, 1600, 1800, 2000, 2200, 2400, 2600, 2800])
  assert.deepEqual(ticks(3000, 300), [1000, 2000])
})

test("the scale on the air counts up in upper and down in lower sideband", () => {
  const usb = { dialHz: 14_070_150, side: 1 } as const
  assert.deepEqual(airTicks(usb, 3000, 300), [{ hz: 850, text: "14 071" }, { hz: 1850, text: "14 072" }, { hz: 2850, text: "14 073" }])
  const lsb = { dialHz: 3_580_000, side: -1 } as const
  assert.deepEqual(airTicks(lsb, 3000, 300).map((m) => [m.hz, m.text]), [[2000, "3 578"], [1000, "3 579"]])
  assert.equal(airTicks(usb, 3000, 900)[0]!.text, "14 070.5")
  assert.equal(airText(onAir(lsb, 1500)), "3 578.50")
  assert.deepEqual(["USB", "PKTLSB", "CW", "FM", ""].map(sideOf), [1, -1, null, null, null])
  // What was at 2000 Hz is at 1000 Hz with the new dial.
  for (const air of [usb, lsb]) assert.equal(onAir({ ...air, dialHz: dialFor(air, 2000, 1000) }, 1000), onAir(air, 2000))
})

test("each speed shows as many lines as it says, and keeps short signals", () => {
  for (const speed of SPEEDS) {
    const pace = new Pace()
    let shown = 0
    let brightest = 0
    for (let n = 0; n < 400; n++) {
      const got = pace.push(line([n === 203 ? 250 : 3]), speed)
      if (got) shown += got.times
      brightest = Math.max(brightest, got?.line.levels[0] ?? 0)
    }
    assert.equal(shown, 400 * speed, `${speed}`)
    assert.equal(brightest, 250, `${speed}`)
  }
  // Another sample rate in between is not mixed in.
  const pace = new Pace()
  pace.push(line([200, 200]), 0.5)
  assert.deepEqual(pace.push(line([1]), 0.5)?.line.levels, [1])
})

test("soft edges keep a signal where it is", () => {
  const levels = Array.from({ length: 30 }, (_, n) => (n === 10 ? 200 : 0))
  const soft = smoothColumns(line(levels), 300, 300)
  assert.equal(soft.indexOf(Math.max(...soft)), 104)
  assert.ok(soft[100]! < soft[103]! && soft[109]! < soft[106]! && soft[95]! > 0)
  assert.deepEqual(smoothColumns(line(levels), 300, 30), columns(line(levels), 300, 30))
})

test("limits move the colors and stay inside them", () => {
  const words = Uint32Array.from({ length: 256 }, (_, n) => n)
  assert.deepEqual(limited(words, 0, 60), words)
  const less = limited(words, 10, 20)
  assert.deepEqual([less[0], less[42], less[85], less[128], less[255]], [0, 0, 128, 255, 255])
})

test("a new line leaves the colors of older lines alone", () => {
  // Colors a row as the shared shader does: its bytes over its range, placed in the range of the picture.
  const ranges = new Map<number, [number, number]>()
  const stored = new Map<number, Uint8Array>()
  let shown: number[][] = []
  const body = onGpu({
    resize() {},
    setPalette() {},
    putRow(y, bytes, range) {
      stored.set(y, bytes)
      ranges.set(y, [...range])
    },
    draw(head, lo, hi) {
      shown = [0, 1, 2].map((n) => (head + n) % 3).filter((y) => stored.has(y)).map((y) => {
        const [low, high] = ranges.get(y)!
        return [...stored.get(y)!].map((v) => Math.min(255, Math.max(0, Math.floor((255 * (low + (v * (high - low)) / 255 - lo)) / Math.max(1, hi - lo) + 0.5))))
      })
    },
  })
  const words = new Uint32Array(256)
  const all = Uint8Array.from({ length: 256 }, (_, n) => n)
  body.put(2, all)
  body.draw(2, words, "")
  assert.deepEqual(shown, [[...all]])
  body.put(1, Uint8Array.of(3, 200))
  body.draw(1, words, "")
  assert.deepEqual(shown, [[3, 200], [...all]])
})

test("a time line is where a new step began", () => {
  const t = Date.UTC(2026, 11, 23, 20, 0, 0)
  assert.deepEqual(guides([t + 10_050, t + 10_010, t + 9_990, t + 5_000, t - 20], 10), [{ row: 1, text: "20:00:10" }, { row: 3, text: "20:00:00" }])
  assert.deepEqual(guides([t + 10_010, t + 9_990], 0), [])
  // Lines of a recording have no time, and a clock set back starts no step.
  assert.deepEqual(guides([t + 10_010, null, t - 50], 10), [])
  assert.deepEqual(guides([t - 50, t + 10], 10), [])
})

test("the waterfall can begin above 0 Hz", () => {
  const levels = Array.from({ length: 300 }, (_, n) => (n === 123 ? 200 : 5))
  // 1230 Hz stands in the middle of 230 to 2230.
  assert.deepEqual([...columns(line(levels), 2230, 200, 230).entries()].filter(([, v]) => v === 200).map(([x]) => x), [100])
  const soft = smoothColumns(line(levels), 1330, 200, 1130)
  assert.equal(soft.indexOf(Math.max(...soft)), 104)
  assert.deepEqual(ticks(3000, 900, 1000), [1200, 1400, 1600, 1800, 2000, 2200, 2400, 2600, 2800])
  assert.deepEqual(airTicks({ dialHz: 14_070_150, side: 1 }, 3000, 300, 1000), airTicks({ dialHz: 14_070_150, side: 1 }, 3000, 300).filter((m) => m.hz > 1000))
})
