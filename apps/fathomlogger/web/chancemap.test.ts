import assert from "node:assert/strict"
import test from "node:test"

import type { ChanceMap } from "./api.ts"
import { chanceMapText, chanceSquares, readChanceChoice, saveChanceChoice } from "./chancemap.ts"

const map: ChanceMap = { hour: 9, counted: 40, rough: 3, squares: [
  { west: -80, south: 40, bands: [{ band: "20M", worked: 2, active: 40, sure: 0.02 }, { band: "40M", worked: 8, active: 12, sure: 0.52 }] },
  { west: 130, south: 35, bands: [{ band: "20M", worked: 6, active: 40, sure: 0.11 }] },
] }

test("each square has the color of its best band, or of the one that is chosen", () => {
  const all = chanceSquares(map, "")
  assert.equal(all.length, 2)
  assert.equal(all[0]!.title, "In your log at about 09 UTC: 40M on 8 of 12 days, 20M on 2 of 40 days")
  assert.notEqual(all[0]!.color, all[1]!.color)
  assert.deepEqual(chanceSquares(map, "20m").map((s) => s.title.split(": ")[1]), ["20M on 2 of 40 days", "20M on 6 of 40 days"])
  assert.equal(chanceSquares(map, "10M").length, 0)
  assert.equal(chanceMapText(map, "10M"), "Your log has nothing on 10M at about 09 UTC")
  assert.equal(chanceMapText(map, ""), "Your log at about 09 UTC, the best band of each square: 40 contacts. 3 without a grid stand in the middle of their country")
  assert.deepEqual(chanceSquares(null, ""), [])
})

test("the choice is kept, and is off at first", () => {
  const kept = new Map<string, string>()
  const store = { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v) }
  assert.deepEqual(readChanceChoice(store), { on: false, season: true })
  saveChanceChoice({ on: true, season: false }, store)
  assert.deepEqual(readChanceChoice(store), { on: true, season: false })
})
