import assert from "node:assert/strict"
import { test } from "node:test"

import { Occupancy } from "./occupancy.ts"

const LOW = 14_000_000
const HIGH = 14_010_000
/** 10 Hz a column, with signals at these frequencies. */
const line = (...signals: number[]) => Float32Array.from({ length: 1000 }, (_, i) => (signals.some((s) => Math.abs(LOW + i * 10 - s) < 30) ? -60 : -100 + (i % 3)))

/** Ten lines a second, from `first` to `last`. */
function hear(o: Occupancy, first: number, last: number, of: (second: number) => number[]): Occupancy {
  for (let n = first * 10; n < last * 10; n++) o.add(line(...of(Math.floor(n / 10))), LOW, HIGH, 1000 + n * 100)
  return o
}
const heard = (seconds: number, of: (second: number) => number[]) => hear(new Occupancy(), 0, seconds, of)

test("the share follows how long a signal was there", () => {
  const o = heard(120, (s) => (s % 2 ? [14_002_000, 14_005_000] : [14_002_000]))
  assert.ok(o.share(14_002_000)! > 0.99)
  assert.ok(Math.abs(o.share(14_005_000)! - 0.5) < 0.1)
  assert.equal(o.share(14_008_000), 0)
  assert.equal(o.share(14_020_000), null)
  const shares = o.shares(LOW, HIGH, 10)
  assert.ok(shares[2]! > 0.99 && shares[8] === 0)
  o.forget()
  assert.equal(o.share(14_002_000), null)
})

test("a clear stretch is wide enough, near, and not where others were reported", () => {
  const o = heard(90, () => [14_002_000, 14_005_000])
  const clear = o.clear(LOW, HIGH, 500, 14_005_100)
  assert.equal(clear.length, 3)
  assert.ok(clear[0]!.fromHz > 14_005_000 && clear[0]!.fromHz < 14_005_100)
  assert.equal(Occupancy.place(clear[0]!, 500, 14_005_100), clear[0]!.fromHz + 250)
  assert.equal(Occupancy.place(clear[0]!, 500, 14_007_000), 14_007_000)
  const taken = o.clear(14_006_000, 14_008_000, 500, 14_007_000, [14_007_000])
  assert.ok(taken.length === 2 && taken.every((c) => c.toHz <= 14_006_775 || c.fromHz >= 14_007_225))
  assert.deepEqual(o.clear(LOW, HIGH, 9_000, LOW), [])
})

test("half a minute is too short to call a frequency clear", () => {
  assert.deepEqual(heard(30, () => []).clear(LOW, HIGH, 500, LOW), [])
})

test("a busy hour ago counts less than a quiet quarter now", () => {
  const o = hear(new Occupancy(60_000), 0, 60, () => [14_005_000])
  hear(o, 60, 400, () => [])
  assert.ok(o.share(14_005_000)! < 0.02)
  assert.ok(o.clear(LOW, HIGH, 500, 14_005_000).some((c) => c.fromHz < 14_005_000 && c.toHz > 14_005_000))
})

test("noise alone is clear, with fine and with coarse columns", () => {
  // The power of noise in one column has an exponential distribution.
  let seed = 1
  const random = () => ((seed = (seed * 48271) % 2147483647) / 2147483647)
  for (const columns of [3000, 300]) {
    const o = new Occupancy()
    for (let n = 0; n < 1500; n++) o.add(Float32Array.from({ length: columns }, () => -100 + 10 * Math.log10(-Math.log(random()))), LOW, HIGH, 1000 + n * 50)
    const clear = o.clear(LOW, HIGH, 500, LOW).reduce((sum, c) => sum + c.toHz - c.fromHz, 0)
    assert.ok(clear > 8_000, `${columns} columns: ${clear} Hz of 10000 are clear`)
  }
})

test("the nearest clear place has room on both sides", () => {
  const o = heard(90, () => [14_002_000, 14_005_000])
  const at = o.clearNear(LOW, HIGH, 500, 14_005_000)!
  assert.ok(Math.abs(at - 14_005_000) >= 250 && Math.abs(at - 14_005_000) < 400)
  assert.equal(new Occupancy().clearNear(LOW, HIGH, 500, LOW), null)
})

test("nothing is known beyond the filter of the receiver", () => {
  const o = new Occupancy()
  const row = line(14_005_000).map((db, i) => (i >= 900 ? -130 : db))
  for (let n = 0; n < 900; n++) o.add(row, LOW, HIGH, 1000 + n * 100)
  assert.equal(o.share(14_009_500), null)
  assert.ok(o.clear(LOW, HIGH, 500, HIGH).every((c) => c.toHz <= 14_009_000))
})

test("a crash over the whole band is no traffic", () => {
  const o = heard(90, () => [14_005_000])
  const crash = line().map((db, i) => (i > 450 ? -50 : db))
  for (let n = 0; n < 100; n++) o.add(crash, LOW, HIGH, 100_000 + n * 100)
  assert.equal(o.share(14_008_000), 0)
  assert.ok(o.share(14_005_000)! > 0.99)
})
