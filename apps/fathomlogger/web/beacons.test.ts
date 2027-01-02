import assert from "node:assert/strict"
import { test } from "node:test"

import { beaconMarks } from "@fathom/map/beacons"
import { DEFAULT_DISPLAY } from "@fathom/map/display"
import { beaconText, readBeacons, saveBeacons } from "./beacons.ts"
import { logMap } from "./map.ts"
import { cellsOf } from "./mapview.ts"

const at = Date.parse("2026-01-01T00:00:40Z")

test("the line says whose turn it is on the bands that are shown", () => {
  assert.equal(beaconText(at), "Beacons by this computer's clock: 20m ZL6B, 17m KH6RS, 15m W6WX, 12m VE8AT, 10m 4U1UN")
  assert.equal(beaconText(at, "15M"), "Beacons by this computer's clock: 15m W6WX")
  assert.match(beaconText(at, "40M"), /^No beacons on 40m/)
})

test("beacons are on the map and in no grid of worked or heard stations", () => {
  const { rows } = logMap([], [], [], "FN31", at, null, () => false, beaconMarks(at))
  assert.equal(rows.length, 18)
  assert.ok(rows.every((r) => r.location.kind === "point" && r.observation.layer === "beacons"))
  assert.deepEqual(cellsOf(rows, { ...DEFAULT_DISPLAY, cells: { ...DEFAULT_DISPLAY.cells, on: true } }, undefined, at), [])
})

test("they are off until turned on", () => {
  const all = new Map<string, string>()
  const store = { getItem: (k: string) => all.get(k) ?? null, setItem: (k: string, v: string) => void all.set(k, v) }
  assert.equal(readBeacons(store), false)
  saveBeacons(true, store)
  assert.equal(readBeacons(store), true)
})
