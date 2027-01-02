import assert from "node:assert/strict"
import { test } from "node:test"

import { areaText, boundsOf, endText, megabytes, readStreets, saveStreets, streetNote } from "./streets.ts"

test("the street map is off until it is turned on, and the choice is kept", () => {
  const kept = new Map<string, string>()
  const store = { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v) }
  const first = readStreets(store)
  assert.equal(first.on, false)
  saveStreets({ ...first, on: true, style: "paper" }, store)
  assert.deepEqual(readStreets(store), { ...first, on: true, style: "paper" })
})

test("an area says its size and what it lacks", () => {
  assert.deepEqual([0, 5_000, 4_240_000, 21_300_000].map(megabytes), ["0.0 MB", "under 0.1 MB", "4.2 MB", "21 MB"])
  const area = { id: 1, name: "Camp", have: 10, of: 12, bytes: 4_240_000 }
  assert.equal(areaText(area), "4.2 MB, 2 of 12 pieces missing")
  assert.equal(areaText({ ...area, have: 12 }), "4.2 MB")
  const end = { id: 1, cut: 0, stopped: false, problem: null }
  assert.match(endText(end, "Camp"), /^Camp is kept/)
  assert.match(endText({ ...end, cut: 9 }, "Camp"), /at most 50 MB/)
  assert.match(endText({ ...end, stopped: true }, "Camp"), /not complete/)
  assert.match(endText({ ...end, problem: "OpenFreeMap answered with code 500" }, "Camp"), /code 500$/)
})

test("a line says why part of the street map is missing", () => {
  const fine = { round: false, offline: false, missing: 0, problem: "" }
  assert.equal(streetNote(fine), "")
  assert.match(streetNote({ ...fine, round: true }), /Mercator/)
  assert.match(streetNote({ ...fine, missing: 2 }), /^Asking/)
  assert.match(streetNote({ ...fine, missing: 2, offline: true, problem: "x" }), /offline$/)
  assert.equal(streetNote({ ...fine, missing: 2, problem: "no answer" }), "no answer")
})

test("the area to keep is what the map shows", () => {
  const plain = { kind: "mercator" } as const
  const all = boundsOf(plain, { center: { x: 0, y: 0 }, zoom: 1 })!
  assert.deepEqual([all.west, all.east], [-180, 180])
  assert.ok(all.north > 85 && all.south < -85)
  const near = boundsOf({ ...plain, centerLon: 175 }, { center: { x: 0.02, y: -0.3 }, zoom: 20 })!
  assert.ok(near.south > 40 && near.south < near.north && near.east > near.west && near.east - near.west < 19)
  assert.equal(boundsOf({ kind: "azimuthal", home: { lat: 41.7, lon: -72.7 } } as Parameters<typeof boundsOf>[0], { center: { x: 0, y: 0 }, zoom: 1 }), undefined)
})
