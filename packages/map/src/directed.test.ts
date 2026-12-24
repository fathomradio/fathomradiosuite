import assert from "node:assert/strict"
import { test } from "node:test"

import { directedArea, entityArea, entityLand } from "./directed.ts"
import { countries, isInside, states } from "./places.ts"

const covers = (word: string, lat: number, lon: number) => directedArea(word)!.regions.some((r) => isInside(r, { lat, lon }))

test("a continent holds its countries and not its neighbors", () => {
  assert.equal(directedArea("eu")?.name, "Europe")
  assert.ok(covers("EU", 50, 10) && !covers("EU", 40, -100) && !covers("EU", 25, 10))
  assert.ok(covers("NA", 40, -100) && covers("NA", 23, -102) && !covers("NA", -10, -55))
  assert.ok(covers("SA", -10, -55) && covers("AF", 0, 25) && covers("AS", 30, 105) && covers("OC", -25, 135) && covers("AN", -80, 0))
})

test("every country is in one continent at most", () => {
  const all = ["AF", "AN", "AS", "EU", "NA", "OC", "SA"].flatMap((c) => directedArea(c)!.regions)
  assert.equal(new Set(all).size, all.length)
  const rings = all.flatMap((r) => r.rings.map((ring) => JSON.stringify(ring)))
  assert.equal(new Set(rings).size, rings.length)
  // The French islands in the far south belong to none.
  assert.deepEqual(countries().filter((r) => !all.some((a) => a === r || (a.code && a.code === r.code))).map((r) => r.code), ["TF"])
})

test("Russia is cut near the Urals, and far parts are where they lie", () => {
  for (const [lat, lon] of [[55, 40], [66, 45], [74, 57]] as const) assert.ok(covers("EU", lat, lon) && !covers("AS", lat, lon), `${lat} ${lon}`)
  for (const [lat, lon] of [[56, 75], [66, 120], [66, -175]] as const) assert.ok(covers("AS", lat, lon) && !covers("EU", lat, lon), `${lat} ${lon}`)
  assert.ok(covers("SA", 4, -53) && !covers("EU", 4, -53))
  assert.ok(covers("OC", 19.6, -155.5) && !covers("NA", 19.6, -155.5))
})

test("states and provinces, and no word that could be two", () => {
  assert.equal(directedArea("TX")?.name, "Texas")
  assert.equal(directedArea("ON")?.name, "Ontario")
  assert.equal(directedArea("USA")?.name, "United States")
  const short = states().filter((r) => /^(US|CA)-/.test(r.code)).map((r) => r.code.slice(3))
  assert.equal(new Set(short).size, short.length)
  for (const continent of ["AF", "AN", "AS", "EU", "OC", "SA"]) assert.ok(!short.includes(continent))
})

test("the edge leaves out the borders inside and the date line", () => {
  const near = (word: string, lat: number, lon: number) =>
    directedArea(word)!.edge.some((line) => line.some((p) => Math.hypot(p.lat - lat, p.lon - lon) < 1))
  // The middle of the 49th parallel is inside North America and an edge of the United States.
  assert.ok(!near("NA", 49, -110) && near("USA", 49, -110))
  assert.ok(directedArea("EU")!.edge.every((line) => line.every((p, i) => !i || Math.abs(p.lon) !== 180 || line[i - 1]!.lon !== p.lon)))
  // One state alone keeps its whole outline.
  const { edge, regions } = directedArea("KS")!
  assert.equal(edge.reduce((n, line) => n + line.length - 1, 0), regions[0]!.rings.reduce((n, ring) => n + ring.length, 0))
})

test("DX, prefixes and odd words are no area", () => {
  for (const word of ["DX", "JA", "VK", "W1", "TEST", "", "constructor", "NSW", "123"]) assert.equal(directedArea(word), undefined)
})

test("an entity is outlined without the parts that count by themselves", () => {
  const has = (entity: string, lat: number, lon: number) => entityArea(entity)!.regions.some((r) => isInside(r, { lat, lon }))
  assert.ok(has("France", 47, 2) && !has("France", 42.2, 9.1) && !has("France", 4, -53))
  assert.ok(has("Italy", 43, 12) && has("Italy", 37.5, 14) && !has("Italy", 40, 9))
  assert.ok(has("Greece", 39.5, 22) && !has("Greece", 35.2, 25))
  assert.ok(has("Norway", 61, 9) && !has("Norway", 78.5, 16))
  assert.ok(has("United States", 39, -98) && !has("United States", 65, -150) && has("Alaska", 65, -150))
  assert.ok(has("European Russia", 55, 40) && !has("European Russia", 56, 75) && has("Asiatic Russia", 56, 75))
  assert.ok(has("West Malaysia", 4, 102) && !has("West Malaysia", 4, 115) && has("East Malaysia", 4, 115))
  assert.ok(has("Northern Ireland", 54.6, -6.7) && has("Corsica", 42.2, 9.1) && has("French Guiana", 4, -53) && has("Crete", 35.2, 25))
  assert.ok(has("Somalia", 3, 44) && has("Somalia", 9.5, 45) && has("DPR of Korea", 40, 127) && has("Republic of Korea", 36.5, 128))
  assert.equal(entityLand("Japan"), entityLand("Japan"))
  assert.ok(has("Fed. Rep. of Germany", 51, 10))
  for (const none of ["Kaliningrad", "England", "United Kingdom", "Malaysia", "", "constructor"]) assert.equal(entityArea(none), undefined)
})
