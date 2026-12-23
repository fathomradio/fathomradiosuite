import assert from "node:assert/strict"
import { test } from "node:test"

import { DEFAULT_DISPLAY } from "@fathom/map/display"
import { buildStationList } from "@fathom/map/stations"
import type { Decode } from "./bus.ts"
import { cellsOf, projectionFor, readDisplay, readProjection, readViews, saveDisplay, trafficOf } from "./mapview.ts"

const store = () => {
  const all = new Map<string, string>()
  return { getItem: (k: string) => all.get(k) ?? null, setItem: (k: string, v: string) => void all.set(k, v) }
}

test("the map is kept as it was left", () => {
  const kept = store()
  assert.deepEqual([readDisplay(kept), readProjection(kept), readViews(kept).length], [DEFAULT_DISPLAY, "mercator", 6])
  const display = { ...DEFAULT_DISPLAY, moon: true }
  saveDisplay(display, kept)
  assert.deepEqual(readDisplay(kept), display)
  assert.equal(projectionFor("azimuthal", undefined).kind, "mercator")
  assert.equal(projectionFor("azimuthal", { lat: 41.5, lon: -73 }).kind, "azimuthal")
})

test("a message says whom it is for, and a plain spot does not", () => {
  const of = (message?: string) => trafficOf(message === undefined ? {} : { decode: { message } as Decode }, "N0CALL")
  assert.deepEqual([of(), of("CQ K1ABC FN31"), of("CQ DX K1ABC FN31"), of("N0CALL K1ABC -10"), of("K1ABD K1ABC RR73")], [undefined, "cq", "directed-cq", "own", "conversation"])
})

test("a worked grid with a new spot is split, and old spots fade out", () => {
  const now = Date.UTC(2026, 11, 23)
  const rows = buildStationList([
    { sourceId: "1", label: "K1ABC", layer: "confirmed", confirmed: true, locator: "FN31", observedAt: now - 1e9 },
    { sourceId: "a", label: "K1ABD", layer: "spots", traffic: "cq", locator: "FN31", observedAt: now - 60_000 },
    { sourceId: "b", label: "W1AMXY", layer: "spots", traffic: "cq", locator: "FN42", observedAt: now - 16 * 60_000 },
  ], { now })
  assert.deepEqual(cellsOf(rows, DEFAULT_DISPLAY, undefined, now), [])
  const on = { ...DEFAULT_DISPLAY, cells: { ...DEFAULT_DISPLAY.cells, on: true } }
  const cells = cellsOf(rows, on, undefined, now)
  assert.deepEqual(cells.map((c) => [c.locator, c.split, c.log, c.live]), [["FN31", true, "confirmed", "cq"]])
})
