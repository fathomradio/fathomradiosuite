import assert from "node:assert/strict"
import { test } from "node:test"

import { DEFAULT_DISPLAY, gridLabels, nightLayers, parseDisplay, ringDistances, viewBounds } from "./display.ts"
import { parseLocator } from "./geo.ts"
import { project, type Projection } from "./projection.ts"

const mercator: Projection = { kind: "mercator" }
const at = (locator: string, zoom: number, projection = mercator) => ({ center: project(projection, parseLocator(locator)!.center)!, zoom })

test("stored settings are read back, and nonsense is the usual", () => {
  const changed = structuredClone(DEFAULT_DISPLAY)
  changed.lines.rings = { on: true, color: "#ff0000", opacity: 0.5, width: 2 }
  changed.night = { on: true, from: 3, opacity: 0.2 }
  changed.cells.colors.cq = "#123456"
  assert.deepEqual(parseDisplay(JSON.stringify(changed)), changed)
  for (const bad of [null, undefined, "", "{", "[]", "7", '{"lines":3,"cells":{"colors":[]},"night":null}']) assert.deepEqual(parseDisplay(bad), DEFAULT_DISPLAY)
  const odd = parseDisplay('{"spacingDeg":0.001,"ringsKm":1,"night":{"opacity":9,"from":7},"lines":{"coast":{"color":"url(//x)","width":99}}}')
  assert.deepEqual([odd.spacingDeg, odd.ringsKm, odd.night, odd.lines.coast.color, odd.lines.coast.width], [30, 2500, { on: true, from: 1, opacity: 1 }, "currentColor", 5])
})

test("rings stop short of the far side of the earth", () => {
  assert.deepEqual(ringDistances(5000), [5000, 10_000, 15_000, 20_000])
  assert.deepEqual([ringDistances(0), ringDistances(Number.NaN)], [[], []])
})

test("shading starts at the chosen depth and is darkest at night", () => {
  const layers = (from: 1 | 2 | 3 | 4, opacity = 0.4) => nightLayers({ on: true, from, opacity })
  assert.deepEqual([1, 3, 4].map((from) => layers(from as 1).map((l) => l.below)), [[0, -6, -12, -18], [-12, -18], [-18]])
  // Seen through all layers, as much light is left as was asked for.
  for (const opacity of [0.4, 1]) assert.ok(Math.abs(layers(1, opacity).reduce((light, l) => light * (1 - l.opacity), 1) - (1 - opacity)) < 1e-12)
  assert.deepEqual([nightLayers({ on: false, from: 1, opacity: 1 }), layers(1, 0)], [[], []])
})

test("fields are named from afar and squares from close, only those in view", () => {
  const far = gridLabels(mercator, { center: { x: 0, y: 0 }, zoom: 1 })
  assert.ok(far.length > 250 && far.every((l) => l.locator.length === 2))
  const near = gridLabels(mercator, at("FN31", 32))
  assert.ok(near.some((l) => l.locator === "FN31") && near.length < 100)
  assert.ok(near.every((l) => l.locator.length === 4))
  const home = { kind: "azimuthal", home: parseLocator("FN31")!.center } as const
  assert.ok(gridLabels(home, { center: { x: 0, y: 0 }, zoom: 16 }).some((l) => l.locator === "FN31"))
})

test("the view across the date line and over a pole", () => {
  const home = { kind: "azimuthal", home: { lat: 0, lon: 179 } } as const
  const box = viewBounds(home, { center: { x: 0, y: 0 }, zoom: 16 })!
  assert.ok(box.west < 179 && box.east > 181 && box.east < 200, JSON.stringify(box))
  const names = gridLabels(home, { center: { x: 0, y: 0 }, zoom: 16 }).map((l) => l.locator)
  assert.ok(names.includes("RJ90") && names.includes("AJ00"), names.join(" "))
  const north = viewBounds({ kind: "azimuthal", home: { lat: 88, lon: 10 } }, { center: { x: 0, y: 0 }, zoom: 16 })!
  assert.deepEqual([north.north, north.west, north.east], [90, -180, 180])
})
