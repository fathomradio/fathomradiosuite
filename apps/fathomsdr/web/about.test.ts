import assert from "node:assert/strict"
import { test } from "node:test"
import { readAbout, title, type About } from "./about.ts"

const station: About = { identity: "0AB2", call: null, names: [], partialName: null, kind: null, text: null, complete: false, traffic: false, now: true }

test("the title is the best that is known", () => {
  assert.equal(title(station), "Station 0AB2")
  assert.equal(title({ ...station, partialName: "FA__OM" }), "FA__OM")
  assert.equal(title({ ...station, names: ["FATHOM"], partialName: "FATHOM" }), "FATHOM")
  assert.equal(title({ ...station, names: ["FATHOM"], call: "KXYZ" }), "FATHOM (KXYZ)")
  assert.equal(title({ ...station, names: ["KXYZ"], call: "KXYZ" }), "KXYZ")
})

test("names that take turns are not taken for the name", () => {
  assert.equal(title({ ...station, names: ["MADE UP", "FATHOM"] }), "Station 0AB2")
  assert.equal(title({ ...station, names: ["MADE UP", "FATHOM"], call: "KXYZ" }), "KXYZ")
})

test("nothing yet is null", () => assert.equal(readAbout("null"), null))
