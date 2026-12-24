import { test } from "node:test"
import assert from "node:assert/strict"
import { keyingRows, kinds, ROW_S } from "./src/keying.ts"
import { doing, labelWidthPx, stationMarks } from "./src/stations.ts"
import { readWaterfall } from "./src/waterfall-view.ts"

test("the last seconds are cut into rows that end with the last mark", () => {
  assert.deepEqual(keyingRows([]), [])
  assert.deepEqual(keyingRows([[1, 0.5], [2, 1]]), [[[4, 0.5], [5, 1]]])
  // A mark across the edge shows in both rows.
  const rows = keyingRows([[1, 1], [6.5, 1], [12, 1]])
  assert.equal(rows.length, 2)
  assert.deepEqual(rows[0], [[0, 1], [5.5, 0.5]])
  assert.deepEqual(rows[1], [[0, 0.5], [5, 1]])
  const long = keyingRows(Array.from({ length: 100 }, (_, n) => [n, 0.5]))
  assert.equal(long.length, 3)
  assert.ok(long.every((bars) => bars.every(([at, length]) => at >= 0 && at + length <= ROW_S + 1e-9)))
})

test("kinds that were not heard are left out", () => {
  const some = { count: 3, mean: 1, spread: 0 }
  const none = { count: 0, mean: 0, spread: 0 }
  const names = kinds({ ditS: 0.05, marks: [], dits: some, dahs: some, inside: some, between: none, words: none }).map((k) => k.name)
  assert.deepEqual(names, ["Dits", "Dahs", "Gaps inside letters"])
})

test("a label says what the station did last", () => {
  assert.equal(doing("CQ CQ DE N0CALL K"), "CQ")
  assert.equal(doing("QRL? DE N0CALL"), "QRL?")
  assert.equal(doing("QRL? CQ CQ DE N0CALL"), "CQ")
  assert.equal(doing("CQ DE N0CALL K1ABC 5NN"), "5NN")
  assert.equal(doing("K1ABC 599 TU"), "5NN")
  // Part of another word is not it.
  assert.equal(doing("W1AMXY/5 QRLX CONTEST"), "")
  const channel = { id: 1, frequencyHz: 700, wpm: 20, snrDb: 10, text: "CQ CQ DE N0CALL ", callsigns: ["N0CALL"] }
  const [mark] = stationMarks([channel], [], (hz) => 7_000_000 + hz)
  assert.deepEqual([mark.doing, mark.tail], ["CQ", "CQ CQ DE N0CALL"])
  assert.ok(labelWidthPx({ call: "N0CALL", doing: "QRL?" }) > labelWidthPx({ call: "N0CALL", doing: "CQ" }))
})

test("the click filter is off until chosen", () => {
  assert.equal(readWaterfall(null).hideClicks, false)
  assert.equal(readWaterfall('{"hideClicks":true}').hideClicks, true)
  assert.equal(readWaterfall('{"hideClicks":"yes"}').hideClicks, false)
})
