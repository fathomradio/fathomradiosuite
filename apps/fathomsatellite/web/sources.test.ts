import assert from "node:assert/strict"
import { test } from "node:test"
import { parseSources, pastedName, withSource } from "./sources.ts"

test("sources survive a round trip, and one stored alone is read", () => {
  const mine = withSource(withSource([], { name: "a.tle", text: "A", imported: 5 }), { name: "b", text: "B", imported: 6 })
  assert.deepEqual(parseSources(JSON.stringify(mine)), mine)
  assert.deepEqual(parseSources('{"name":"old.tle","text":"T","imported":7}'), [{ name: "old.tle", text: "T", imported: 7, on: true, first: false }])
  for (const bad of [null, "", "null", "7", '[{"name":1}]']) assert.deepEqual(parseSources(bad), [])
})

test("opening a file again replaces it and keeps the choices made for it", () => {
  const old = [{ name: "a.tle", text: "A", imported: 5, on: false, first: true }, { name: "b", text: "B", imported: 6, on: true, first: false }]
  assert.deepEqual(withSource(old, { name: "a.tle", text: "new", imported: 9 }), [{ name: "a.tle", text: "new", imported: 9, on: false, first: true }, old[1]])
})

test("pasted elements get a free name", () => {
  const one = withSource([], { name: "Pasted 1", text: "", imported: 0 })
  assert.equal(pastedName(one, " "), "Pasted 2")
  assert.equal(pastedName(one, " mine "), "mine")
})
