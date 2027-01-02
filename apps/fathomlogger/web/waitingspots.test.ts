import assert from "node:assert/strict"
import { test } from "node:test"

import { addWaiting, readWaiting, saveWaiting, stillWaiting, waitingNote } from "./waitingspots.ts"

const NOW = Date.UTC(2026, 11, 23, 18)
const MIN = 60_000
const spot = { call: "K1ABC", hz: 14_044_000, note: "POTA US-9998" }

test("a spot waits for its time and no longer", () => {
  const list = addWaiting([], spot, 10, NOW)
  assert.equal(stillWaiting(list, NOW + 10 * MIN - 1).length, 1)
  assert.equal(stillWaiting(list, NOW + 10 * MIN).length, 0)
  assert.equal(stillWaiting(list, NOW - 5 * MIN).length, 0, "the clock was set back")
  assert.equal(waitingNote(list[0]!, NOW + 4 * MIN), "4 min ago, 6 min left")
  assert.equal(addWaiting([], spot, 9999, NOW)[0]!.until, NOW + 10 * MIN)
})

test("the same station is not listed twice, and the list stays short", () => {
  let list = addWaiting([], spot, 10, NOW)
  list = addWaiting(list, { ...spot, hz: spot.hz + 500, note: "again" }, 10, NOW + MIN)
  assert.deepEqual(list.map((s) => s.note), ["again"])
  list = addWaiting(list, { ...spot, hz: 7_030_000 }, 10, NOW + MIN)
  assert.equal(list.length, 2)
  for (let i = 0; i < 30; i++) list = addWaiting(list, { ...spot, hz: 7_030_000 + i * 5000 }, 30, NOW + MIN)
  assert.equal(list.length, 20)
})

test("a restart keeps them, and nonsense is nothing", () => {
  let kept: string | null = null
  const store = { getItem: () => kept, setItem: (_: string, v: string) => { kept = v } }
  assert.deepEqual(readWaiting(store, NOW), [])
  saveWaiting(store, addWaiting([], spot, 5, NOW))
  assert.equal(readWaiting(store, NOW + MIN)[0]!.call, "K1ABC")
  assert.deepEqual(readWaiting(store, NOW + 6 * MIN), [])
  for (const bad of ["{", "7", "[null,{}]", `[{"id":"a","call":"K1ABC","note":"","hz":7030000,"at":${NOW},"until":${NOW + 9e9}}]`]) {
    kept = bad
    assert.deepEqual(readWaiting(store, NOW), [])
  }
})
