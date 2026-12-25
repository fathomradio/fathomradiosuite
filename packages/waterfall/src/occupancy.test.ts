import assert from "node:assert/strict"
import { test } from "node:test"

import { Occupancy } from "./occupancy.ts"

const LOW = 14_000_000
const HIGH = 14_010_000
/** 10 Hz a column, with signals at these frequencies. */
const line = (...signals: number[]) => Float32Array.from({ length: 1000 }, (_, i) => (signals.some((s) => Math.abs(LOW + i * 10 - s) < 30) ? -60 : -100 + (i % 3)))

function heard(seconds: number, of: (second: number) => number[]): Occupancy {
  const o = new Occupancy()
  for (let s = 1; s <= seconds; s++) o.add(line(...of(s)), LOW, HIGH, s * 1000)
  return o
}

test("the share follows how long a signal was there", () => {
  const o = heard(120, (s) => (s % 2 ? [14_002_000, 14_005_000] : [14_002_000]))
  assert.ok(o.share(14_002_000)! > 0.99)
  assert.ok(Math.abs(o.share(14_005_000)! - 0.5) < 0.02)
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
  const o = new Occupancy(60_000)
  for (let s = 1; s <= 60; s++) o.add(line(14_005_000), LOW, HIGH, s * 1000)
  for (let s = 61; s <= 400; s++) o.add(line(), LOW, HIGH, s * 1000)
  assert.ok(o.share(14_005_000)! < 0.02)
  assert.ok(o.clear(LOW, HIGH, 500, 14_005_000).some((c) => c.fromHz < 14_005_000 && c.toHz > 14_005_000))
})
