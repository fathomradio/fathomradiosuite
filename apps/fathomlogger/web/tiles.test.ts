import assert from "node:assert/strict"
import { test } from "node:test"

import { nextLine, TAB_ORDER } from "./entry.ts"
import { moveTile, readTiles, resizeTile, saveTiles, tilesFor, USUAL_TILES, type Tiles } from "./tiles.ts"

const line = nextLine({ freqHz: null, mode: "CW", myRef: "" })

test("a hidden box comes back when it would log something unseen", () => {
  const tiles: Tiles = { ...USUAL_TILES, hidden: ["theirRef", "myRef", "exchangeRcvd", "rstSent"] }
  const extra = (over: Partial<typeof line>, problems: string[] = [], contest = false) =>
    tilesFor(tiles, { ...line, ...over }, problems, contest).filter((f) => tiles.hidden.includes(f))
  assert.deepEqual(extra({}), [])
  assert.deepEqual(extra({ theirRef: "US-9998" }), ["theirRef"])
  assert.deepEqual(extra({ myRef: "US-9999" }), ["myRef"], "it carries over from the last contact")
  assert.deepEqual(extra({ rstSent: "539" }), ["rstSent"])
  assert.deepEqual(extra({}, ["theirRef"]), ["theirRef"])
  assert.deepEqual(extra({}, [], true), ["exchangeRcvd"])
  assert.ok(tilesFor(tiles, line, [], false, "myRef").includes("myRef"), "emptied while typing")
})

test("boxes keep a readable width and their place", () => {
  let tiles = moveTile(USUAL_TILES, "comment", -1)
  assert.deepEqual(tiles.order.slice(4, 6), ["comment", "exchangeRcvd"])
  assert.equal(moveTile(USUAL_TILES, "call", -1), USUAL_TILES)
  for (let i = 0; i < 40; i++) tiles = resizeTile(tiles, "call", -1)
  assert.equal(tiles.widths.call, 6)
  for (let i = 0; i < 40; i++) tiles = resizeTile(tiles, "call", 1)
  assert.equal(tiles.widths.call, 30)
})

test("the layout survives a restart, and a damaged one is put right", () => {
  let saved: string | null = null
  const store = { getItem: () => saved, setItem: (_: string, value: string) => { saved = value } }
  assert.deepEqual(readTiles(store), USUAL_TILES)
  const mine: Tiles = resizeTile({ ...moveTile(USUAL_TILES, "myRef", -1), hidden: ["comment"] }, "call", 2)
  saveTiles(store, mine)
  assert.deepEqual(readTiles(store), mine)
  saved = '{"order":["comment","x"],"hidden":["call","myRef"],"widths":{"call":0.1,"comment":"wide"}}'
  const fixed = readTiles(store)
  assert.deepEqual([fixed.order[0], fixed.order.length, fixed.hidden, fixed.widths.call, fixed.widths.comment], ["comment", TAB_ORDER.length, ["myRef"], 6, 10])
  saved = "{"
  assert.deepEqual(readTiles(store), USUAL_TILES)
})
