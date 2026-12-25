import assert from "node:assert/strict"
import { test } from "node:test"

import { counties, countyKey } from "./counties.ts"
import { isInside, states } from "./places.ts"

test("a county has one key however a log spells it", () => {
  assert.equal(countyKey("NM, Doña Ana"), "NM,DONAANA")
  assert.equal(countyKey("nm,DONA ANA"), "NM,DONAANA")
  assert.equal(countyKey("MO,Saint Louis"), countyKey("MO, ST. LOUIS"))
  for (const none of ["", "Hartford", "CT", "CT,", "CT, ."]) assert.equal(countyKey(none), "", none)
})

test("each county is there once, with an outline", () => {
  const all = counties()
  assert.equal(all.length, 3072)
  assert.equal(new Set(all.map((c) => c.code)).size, all.length)
  assert.equal(all.filter((c) => c.code.startsWith("CT,")).length, 8)
  assert.equal(all.filter((c) => c.code.startsWith("AK,")).length, 0)
  for (const { code, rings } of all) assert.ok(rings.length && rings.every((r) => r.length >= 3), code)
})

test("places are in their county, and in no other", () => {
  const at = (lat: number, lon: number) => counties().filter((c) => isInside(c, { lat, lon })).map((c) => c.name)
  assert.deepEqual(at(41.76, -72.68), ["Hartford, CT"])
  assert.deepEqual(at(34.05, -118.24), ["Los Angeles, CA"])
  assert.deepEqual(at(32.31, -106.78), ["Doña Ana, NM"])
  // An independent city is a hole in the county around it.
  assert.deepEqual(at(38.03, -78.48), [])
  assert.deepEqual(at(0, 0), [])
})

test("a county lies in its state", () => {
  const byCode = new Map(states().map((s) => [s.code.slice(3), s]))
  let out = 0
  for (const { code, rings } of counties()) {
    const ring = [...rings].sort((a, b) => b.length - a.length)[0]!
    const lats = ring.map((p) => p.lat)
    const lons = ring.map((p) => p.lon)
    const middle = { lat: (Math.min(...lats) + Math.max(...lats)) / 2, lon: (Math.min(...lons) + Math.max(...lons)) / 2 }
    if (!isInside(byCode.get(code.slice(0, 2))!, middle)) out++
  }
  // The states are drawn coarser, so a few on a coast or an island fall outside.
  assert.ok(out < 40, String(out))
})
