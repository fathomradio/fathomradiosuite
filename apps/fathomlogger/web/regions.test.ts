import assert from "node:assert/strict"
import { test } from "node:test"

import type { AwardSlots } from "./api.ts"
import { loadCounties, readRegions, regionCounts, regionRows, regionTitle, saveRegions, type RegionChoice } from "./regions.ts"

const slot = (key: string, cells: (boolean | null)[], granted = false) => ({ key, name: key, worked: cells.some((c) => c !== null), confirmed: cells.includes(true), granted, cells })
const list: AwardSlots = { bands: ["40M", "20M"], complete: true, slots: [slot("CT", [false, true]), slot("MA", [false, null]), slot("ME", [null, null], true), slot("RI", [null, null])] }
const all: RegionChoice = { award: "was", band: "", mode: "" }
const states = (choice: RegionChoice) => Object.fromEntries(regionRows(choice, list).map((r) => [r.region.code, r.state]))

test("states take the status of the award on a band, in a mode or over all", () => {
  assert.deepEqual(states(all), { "US-CT": "confirmed", "US-MA": "worked", "US-ME": "confirmed", "US-RI": "needed" })
  assert.deepEqual(states({ ...all, band: "20M" }), { "US-CT": "confirmed", "US-MA": "needed", "US-ME": "needed", "US-RI": "needed" })
  assert.deepEqual(states({ ...all, band: "40M" })["US-CT"], "worked")
  // Not worked on that band yet, so the list has no column for it.
  assert.deepEqual(new Set(Object.values(states({ ...all, band: "6M" }))), new Set(["needed"]))
  assert.equal(states({ ...all, mode: "CW" })["US-ME"], "needed")
  assert.deepEqual(regionCounts(regionRows(all, list)), { needed: 1, worked: 1, confirmed: 2 })
  assert.equal(regionTitle(regionRows(all, list)[0]!), "Connecticut: confirmed (40M, 20M*)")
})

test("entities, continents and grids have their land, and one without an outline still counts", () => {
  const named = (key: string, name: string, cells: (boolean | null)[]) => ({ ...slot(key, cells), name })
  const of = (award: RegionChoice["award"], slots: AwardSlots["slots"]) => regionRows({ ...all, award }, { ...list, slots })
  const dxcc = of("dxcc", [named("339", "JA Japan", [true, null]), named("5", "OH0 Aland Islands", [null, false]), named("230", "DL Fed. Rep. of Germany", [null, null])])
  assert.deepEqual(dxcc.map((r) => [r.region.name, r.state, r.region.rings.length > 0]), [["Japan", "confirmed", true], ["Aland Islands", "worked", false], ["Fed. Rep. of Germany", "needed", true]])
  assert.deepEqual(regionCounts(dxcc), { needed: 1, worked: 1, confirmed: 1 })
  const [eu] = of("continents", [named("EU", "EU Europe", [false, null])])
  assert.equal(regionTitle(eu!), "Europe: worked only (40M)")
  assert.ok(eu!.region.rings.length > 5)
  const [grid] = of("usgrids", [named("FN31", "FN31", [null, true])])
  assert.ok(grid!.region.rings[0]!.every((p) => p.lat >= 41 && p.lat <= 42 && p.lon >= -74 && p.lon <= -72))
})

test("counties are colored once their outlines are here", async () => {
  const choice: RegionChoice = { ...all, award: "counties" }
  const log = { ...list, complete: false, slots: [slot("CT, HARTFORD", [false, true]), slot("NM, DONA ANA", [null, null]), slot("AK, FIRST JUDICIAL DISTRICT", [true, null])] }
  assert.deepEqual(regionRows(choice, log), [])
  const rows = regionRows(choice, log, await loadCounties())
  assert.deepEqual(rows.map((r) => [r.region.name, r.state, r.region.rings.length > 0]), [["Hartford, CT", "confirmed", true], ["Doña Ana, NM", "needed", true], ["AK, FIRST JUDICIAL DISTRICT", "confirmed", false]])
  assert.equal(regionTitle(rows[0]!), "Hartford, CT: confirmed (40M, 20M*)")
})

test("nothing is colored without an award or before its list is here", () => {
  assert.deepEqual([regionRows({ ...all, award: "" }, list), regionRows(all, null)], [[], []])
})

test("the choice is kept, and nonsense is none", () => {
  let kept = ""
  saveRegions({ award: "provinces", band: "20M", mode: "Phone" }, { setItem: (_, v) => void (kept = v) })
  assert.deepEqual(readRegions({ getItem: () => kept }), { award: "provinces", band: "20M", mode: "Phone" })
  for (const bad of [null, "", "7", '{"award":"toString"}', '{"award":"waz"}']) assert.equal(readRegions({ getItem: () => bad }).award, "")
  assert.deepEqual(readRegions({ getItem: () => '{"award":"was","band":3,"mode":"x"}' }), all)
})
