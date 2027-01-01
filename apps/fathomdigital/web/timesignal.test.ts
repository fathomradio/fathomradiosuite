import assert from "node:assert/strict"
import { test } from "node:test"
import { aheadText, lately, lockText, search, steadyText, type Found, type Search, type TimeSecond } from "./timesignal.ts"

const second = (tick_db: number, more: Partial<TimeSecond> = {}): TimeSecond => ({ type: "time_second", station: "WWV", tick_db, other_db: null, second: null, utc_ms: null, held: false, ahead_ms: null, ut1_tenths: null, summer: null, leap: null, ...more })

/** A radio, and the strength of the signal at each place. */
function radio(levels: Record<number, number>, act: (r: { hz: number; mode: string; waits: number; on: boolean; stop: boolean }) => void = () => {}) {
  const r = { hz: 14_074_000, mode: "USB", waits: 0, on: true, stop: false }
  const tuned: [number, string | null][] = []
  const lists: Found[][] = []
  const s: Search = {
    dial: () => (r.on ? { hz: r.hz, mode: r.mode } : null),
    tune: async (hz, mode) => {
      tuned.push([hz, mode])
      if (hz === 25e6) return
      r.hz = hz
      r.mode = mode ?? r.mode
    },
    heard: () => (levels[r.hz] ? second(levels[r.hz]!) : null),
    forget: () => {},
    wait: async () => {
      r.waits++
      act(r)
    },
    stopped: () => r.stop,
    report: (found) => lists.push(found),
  }
  return { r, s, tuned, lists }
}

test("the radio stays where the signal is strongest", async () => {
  const { r, s, lists } = radio({ 5e6: 12, 10e6: 21, 15e6: 8 })
  assert.equal(await search(s), "WWV is strongest on 10 MHz")
  assert.deepEqual([r.hz, r.mode], [10e6, "AM"])
  assert.deepEqual(lists.at(-1)!.map((f) => [f.hz / 1e6, f.db, f.why]), [[10, 21, null], [5, 12, null], [15, 8, null], [2.5, null, "No ticks"], [20, null, "No ticks"], [25, null, "The radio did not tune there"]])
})

test("the dial goes back when nothing is heard, on a stop and on a fault", async () => {
  const none = radio({})
  assert.match((await search(none.s))!, /^No time signal/)
  assert.deepEqual(none.tuned.at(-1), [14_074_000, "USB"])
  const stopped = radio({ 5e6: 12 }, (r) => (r.stop = r.waits > 60))
  assert.equal(await search(stopped.s), null)
  assert.deepEqual([stopped.r.hz, stopped.r.mode], [14_074_000, "USB"])
  const lost = radio({ 5e6: 12 }, (r) => (r.on = r.waits < 60))
  assert.match((await search(lost.s))!, /is not responding/)
  assert.deepEqual(lost.tuned.at(-1), [14_074_000, "USB"])
})

test("a dial that somebody turns is left alone", async () => {
  const { r, s } = radio({}, (r) => {
    if (r.waits === 10) r.hz = 7_100_000
  })
  assert.equal(await search(s), "The radio was tuned by hand")
  assert.equal(r.hz, 7_100_000)
})

test("texts", () => {
  assert.deepEqual([aheadText(123.4), aheadText(-1530), aheadText(0.2)], ["123 ms ahead", "1.5 s behind", "right"])
  assert.match(lockText(second(9, { second: 4 })), /^Minute found/)
  assert.match(lockText(null), /^Listening/)
})

test("the spread of the last readings is shown once there are enough", () => {
  const readings = Array.from({ length: 40 }, (_, n) => 120 + (n % 5)).reduce(lately, [] as number[])
  assert.deepEqual([readings.length, steadyText(readings)], [30, "\u00b12 ms in 30 s"])
  assert.equal(steadyText(readings.slice(0, 9)), null)
  // The clock was set, or the time was lost.
  assert.deepEqual(lately(readings, -900), [-900])
  assert.deepEqual(lately(readings, null), [])
})
