import assert from "node:assert/strict"
import { test } from "node:test"

import { columns, ticks } from "./raster.ts"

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
