import assert from "node:assert/strict"
import { test } from "node:test"

import { ColumnRing } from "./src/column-ring.ts"
import { agoText, linesKept, scrolled, shownLines } from "./src/rewind.ts"

function filled(lines: number, capacity: number): ColumnRing {
  const ring = new ColumnRing()
  ring.reset(4, capacity)
  for (let n = 0; n < lines; n += 1) ring.push([n, 0, 0, 0], 1, [0, 1], n * 100)
  return ring
}

test("a picture that was scrolled back stands still while lines come in", () => {
  const ring = filled(100, 200)
  assert.deepEqual(shownLines(ring, 20, null), { count: 20, back: 0, at: 100 })
  const anchor = scrolled(ring, 20, null, 30)!
  assert.equal(anchor, 70)
  for (let n = 100; n < 150; n += 1) ring.push([n, 0, 0, 0], 1, [0, 1], n * 100)
  const shown = shownLines(ring, 20, anchor)
  const top = ring.length - shown.back - 1
  assert.deepEqual([shown.back, shown.at, ring.row(top)[0], ring.time(top)], [80, 70, 69, 6900])
  assert.equal(scrolled(ring, 20, anchor, -80), null, "live again")
  assert.equal(scrolled(ring, 20, anchor, 1000), 20, "no further than the oldest line")
})

test("what is no longer kept cannot be shown", () => {
  const ring = filled(500, 200)
  assert.equal(shownLines(ring, 20, 10).at, 320)
  ring.clear()
  assert.deepEqual(shownLines(ring, 20, 400), { count: 0, back: 0, at: 0 })
})

test("ten minutes are kept, or what fits in the memory", () => {
  assert.equal(linesKept(1000, 25, 400), 15_000)
  assert.equal(linesKept(65_536, 25, 400), 1024)
  assert.equal(linesKept(524_288, 25, 400), 400)
  assert.deepEqual([agoText(34_600), agoText(245_000)], ["0:35", "4:05"])
})

test("lines from before a retune move with it, and nothing is lost on the way back", () => {
  const ring = new ColumnRing()
  ring.reset(4, 3)
  for (const row of [[1, 2, 3, 4], [5, 6, 7, 8], [9, 10, 11, 12], [13, 14, 15, 16]]) ring.push(row)
  ring.shift(1)
  ring.push([17, 18, 19, 20])
  assert.deepEqual([...ring.snapshot()], [0, 9, 10, 11, 0, 13, 14, 15, 17, 18, 19, 20])
  ring.shift(-1)
  assert.deepEqual([...ring.row(2)], [18, 19, 20, 0])
  const untouched = new ColumnRing()
  untouched.reset(4, 2)
  untouched.push([1, 2, 3, 4])
  untouched.shift(3)
  untouched.shift(-3)
  assert.deepEqual([...untouched.row(0)], [1, 2, 3, 4])
})
