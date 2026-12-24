import assert from "node:assert/strict"
import { test } from "node:test"
import { gridTime, noteGrid, readGrids } from "./gridlog.ts"

const store = () => {
  let text: string | null = null
  return { getItem: () => text, setItem: (_: string, v: string) => void (text = v) }
}

test("a change of the profile's grid is noted once, with where it came from", () => {
  const s = store()
  assert.deepEqual(noteGrid("", null, 1, s), [])
  noteGrid("FN31pr", "FN31PR", 2, s)
  noteGrid("fn31PR", null, 3, s)
  noteGrid("FN32", "FN31pr", 4, s)
  noteGrid("", null, 5, s)
  assert.deepEqual(readGrids(s), [{ at: 5, grid: "", from: "hand" }, { at: 4, grid: "FN32", from: "hand" }, { at: 2, grid: "FN31pr", from: "gps" }])
})

test("only the newest fifty stay, and nonsense is no record", () => {
  const s = store()
  for (let n = 0; n < 60; n++) noteGrid(`FN${n + 10}`, null, n, s)
  assert.deepEqual([readGrids(s).length, readGrids(s)[0]!.grid], [50, "FN69"])
  for (const bad of ["{", "7", '[{"at":"x"}]', "[null]"]) assert.deepEqual(readGrids({ getItem: () => bad, setItem: () => {} }), [])
  assert.equal(gridTime(Date.UTC(2026, 11, 24, 3, 20)), "2026-12-24 03:20 UTC")
})
