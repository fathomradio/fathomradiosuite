import assert from "node:assert/strict"
import { test } from "node:test"
import { fromInput, plannedNow, searchFrom, standing, toInput, withSpeed } from "./clock.ts"

test("a planned time stands still until it runs, and keeps its place when the speed changes", () => {
  const still = standing(1_000_000)
  assert.equal(plannedNow(still, 5), plannedNow(still, 500))
  const fast = withSpeed(still, 60, 100)
  assert.deepEqual([100, 101, 110].map((d) => plannedNow(fast, d)), [1_000_000, 1_000_060, 1_000_600])
  const slow = withSpeed(fast, 1, 110)
  assert.equal(plannedNow(slow, 115), 1_000_605)
  assert.equal(plannedNow(withSpeed(slow, 0, 115), 900), 1_000_605)
  // A device's clock that is set back does not turn it around.
  assert.equal(plannedNow(slow, 50), 1_000_600)
})

test("the search starts anew only now and then", () => {
  assert.equal(searchFrom(standing(1234), 9), 1234)
  assert.equal(searchFrom(null, 3700), 3600)
  const fast = withSpeed(standing(720_000), 60, 0)
  assert.equal(new Set(Array.from({ length: 120 }, (_, s) => searchFrom(fast, s))).size, 1)
})

test("times are read in UTC, and odd ones are refused", () => {
  assert.equal(toInput(1_222_038_000), "2008-09-21T23:00:00")
  assert.equal(fromInput("2008-09-21T23:00:00"), 1_222_038_000)
  assert.equal(fromInput("2008-09-21T23:00"), 1_222_038_000)
  for (const bad of ["", "soon", "0026-01-01T00:00", "9026-01-01T00:00"]) assert.equal(fromInput(bad), null)
})
