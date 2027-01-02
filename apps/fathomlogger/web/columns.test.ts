import assert from "node:assert/strict"
import { test } from "node:test"

import { parseLocator } from "@fathom/map/geo"

import { countiesOf, stateOf, columnsFor, inOrder, moved, reach, readLayout, saveLayout, sorted, USUAL, type Layout } from "./columns.ts"
import type { RosterRow } from "./rules.ts"

const row = (call: string, over: Partial<RosterRow> = {}): RosterRow => ({
  call, freqHz: 14_025_000, mhz: "14.025", band: "20M", mode: "CW", sources: ["cluster"], reporter: "N0CALL",
  comment: "", heardMs: 1, dupe: false, needs: [], activations: [], watched: [], ...over,
})
const home = parseLocator("FN31")!.center

test("a heading sorts up, then down, then newest first, and nothing said goes last", () => {
  const spots = [row("K1ABD", { cqZone: 5 }), row("K1ABC"), row("N0CALL", { cqZone: 14 })]
  const calls = (layout: Layout) => inOrder(spots, layout.sort, home).map((s) => s.call)
  const up = sorted(USUAL, "zone")
  assert.deepEqual(calls(up), ["K1ABD", "N0CALL", "K1ABC"])
  const down = sorted(up, "zone")
  assert.deepEqual(calls(down), ["N0CALL", "K1ABD", "K1ABC"])
  assert.deepEqual(calls(sorted(down, "zone")), ["K1ABD", "K1ABC", "N0CALL"])
  assert.deepEqual(calls(sorted(down, "call")), ["K1ABC", "K1ABD", "N0CALL"])
})

test("range and bearing need both grids", () => {
  assert.equal(reach(row("K1ABC"), home), null)
  assert.equal(reach(row("K1ABC", { grid: "FN42" }), null), null)
  const way = reach(row("K1ABC", { grid: "FN42" }), home)!
  assert.ok(way.km > 150 && way.km < 220 && way.bearing! > 40 && way.bearing! < 70, JSON.stringify(way))
  assert.deepEqual(reach(row("K1ABC", { grid: "FN31" }), home), { km: 0, bearing: null })
})

test("band and mode come into view when the spots differ in them", () => {
  const bare: Layout = { ...USUAL, shown: ["comment"] }
  assert.deepEqual(columnsFor(bare, [row("K1ABC"), row("K1ABD")]), ["comment"])
  assert.deepEqual(columnsFor(bare, [row("K1ABC"), row("K1ABD", { band: "40M", mode: "FT8" })]), ["band", "mode", "comment"])
})

test("the layout survives a restart, and a damaged one is put right", () => {
  let saved: string | null = null
  const store = { getItem: () => saved, setItem: (_: string, value: string) => { saved = value } }
  assert.deepEqual(readLayout(store), USUAL)
  const mine = sorted({ ...moved(USUAL, "comment", -1), inks: { mhz: "accent" } }, "km")
  assert.deepEqual(mine.shown.slice(-2), ["spotter", "comment"], "hidden columns keep their places")
  saveLayout(store, mine)
  assert.deepEqual(readLayout(store), mine)
  assert.equal(moved(USUAL, "mhz", -1), USUAL)
  saved = '{"order":["mode","x","mode"],"shown":["mode","x"],"inks":{"mode":"pink"},"sort":{"by":"x"}}'
  const fixed = readLayout(store)
  assert.deepEqual([fixed.order[0], fixed.order.length, fixed.shown, fixed.inks, fixed.sort], ["mode", USUAL.order.length, ["mode"], {}, null])
  saved = "{"
  assert.deepEqual(readLayout(store), USUAL)
})

test("a feed shown by itself can have its own columns", () => {
  const kept = new Map<string, string>()
  const store = { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => { kept.set(k, v) } }
  const all = moved(USUAL, "mode", -1)
  saveLayout(store, all)
  assert.deepEqual(readLayout(store, "cluster"), all, "the shared one until it is changed")
  saveLayout(store, USUAL, "cluster")
  assert.deepEqual([readLayout(store), readLayout(store, "cluster"), readLayout(store, "suite")], [all, USUAL, all])
})

test("a home state is told from one the spot gave, and an open county lists each", () => {
  assert.deepEqual(stateOf({ state: "CT", homeState: "MA" }), { state: "CT", home: false })
  assert.deepEqual(stateOf({ homeState: "MA" }), { state: "MA", home: true })
  assert.equal(stateOf({}), null)
  assert.deepEqual(countiesOf({ counties: ["MA,Hampden", "MA,Hampshire"] }), ["Hampden", "Hampshire"])
  assert.deepEqual(countiesOf({}), [])
})
