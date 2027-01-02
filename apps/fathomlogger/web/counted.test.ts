import assert from "node:assert/strict"
import { test } from "node:test"

import { ALL_COUNT, countedText, readCounted, saveCounted } from "./counted.ts"

test("what counts survives a restart, and a damaged setting counts everything", () => {
  let saved: string | null = null
  const store = { getItem: () => saved, setItem: (_: string, value: string) => { saved = value } }
  assert.deepEqual(readCounted(store), ALL_COUNT)
  const chosen = { station: "N0CALL", grid: "FN31", since: "2026-01-31T13:00", place: "lotw" as const }
  saveCounted(store, chosen)
  assert.deepEqual(readCounted(store), chosen)
  saved = '{"station":7,"grid":"FN31"}'
  assert.deepEqual(readCounted(store), { ...ALL_COUNT, grid: "FN31" })
  saved = "{"
  assert.deepEqual(readCounted(store), ALL_COUNT)
})

test("the rule reads as words", () => {
  assert.equal(countedText(ALL_COUNT), "")
  assert.equal(countedText({ ...ALL_COUNT, station: " n0call", grid: "fn31", since: "2026-01-31T13:00" }), "made as N0CALL, from FN31, since 2026-01-31 13:00 UTC")
})
