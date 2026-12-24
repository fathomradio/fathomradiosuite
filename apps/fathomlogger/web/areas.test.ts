import assert from "node:assert/strict"
import { test } from "node:test"
import { spotAreas } from "./areas.ts"

const spot = { call: "K1ABC", comment: "CQ EU K1ABC FN42", entity: "Japan" }

test("a directed CQ is outlined, and the entity only without a place", () => {
  assert.deepEqual(spotAreas(spot, true).map((a) => a.title), ["K1ABC calls CQ for Europe"])
  assert.deepEqual(spotAreas(spot, false).map((a) => a.title), ["K1ABC calls CQ for Europe", "Japan, by the call. Where K1ABC is, is not known"])
  assert.ok(spotAreas(spot, false).every((a) => a.edge.length > 0))
})

test("nothing is outlined for anyone, for DX, or without a spot", () => {
  for (const comment of ["CQ K1ABC FN42", "CQ DX K1ABC FN42", "CQ POTA K1ABC", "K1ABD K1ABC -10"]) assert.deepEqual(spotAreas({ ...spot, comment }, true), [])
  assert.deepEqual(spotAreas(undefined, false), [])
  assert.deepEqual(spotAreas({ ...spot, comment: "", entity: null }, false), [])
})
