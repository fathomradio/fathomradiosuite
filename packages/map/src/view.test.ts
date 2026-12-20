import assert from "node:assert/strict"
import { test } from "node:test"

import {
  MAX_ZOOM,
  WHOLE_MAP,
  clampView,
  keyMove,
  panBy,
  parseSavedViews,
  saveView,
  viewBox,
  viewToMap,
  zoomAt,
} from "./view.ts"

test("zoom keeps the anchor fixed and clamps", () => {
  const anchor = { x: 0.4, y: -0.2 }
  const v = zoomAt(WHOLE_MAP, 4, anchor)
  assert.equal(v.zoom, 4)
  // The anchor stays at the same fraction of the view.
  const before = { fx: (anchor.x + 1) / 2, fy: (anchor.y + 1) / 2 }
  const after = viewToMap(v, before.fx, before.fy)
  assert.ok(Math.abs(after.x - anchor.x) < 1e-12 && Math.abs(after.y - anchor.y) < 1e-12)
  assert.equal(zoomAt(v, 1000).zoom, MAX_ZOOM)
  assert.deepEqual(zoomAt(v, 0.001), WHOLE_MAP)
})

test("pan stays inside the map", () => {
  const v = panBy({ center: { x: 0, y: 0 }, zoom: 2 }, 5, -5)
  assert.deepEqual(v.center, { x: 0.5, y: -0.5 })
  assert.deepEqual(panBy(WHOLE_MAP, 0.2, 0), WHOLE_MAP)
  assert.deepEqual(clampView({ center: { x: Number.NaN, y: 0 }, zoom: Number.NaN }), WHOLE_MAP)
})

test("viewBox", () => {
  assert.equal(viewBox(WHOLE_MAP, 500), "-500 -500 1000 1000")
  assert.equal(viewBox({ center: { x: 0.5, y: 0 }, zoom: 2 }, 500), "0 -250 500 500")
})

test("keys", () => {
  const z = keyMove(WHOLE_MAP, "+")!
  assert.equal(z.zoom, 2)
  assert.ok(keyMove(z, "ArrowRight")!.center.x > 0)
  assert.ok(keyMove(z, "ArrowUp")!.center.y < 0)
  assert.equal(keyMove(z, "-")!.zoom, 1)
  assert.deepEqual(keyMove(z, "0"), WHOLE_MAP)
  assert.equal(keyMove(z, "a"), undefined)
})

test("six saved views survive a round trip and bad data", () => {
  let slots = saveView([], 0, { name: " Home ", projection: { kind: "mercator" }, view: { center: { x: 0.1, y: 0 }, zoom: 2 } })
  slots = saveView(slots, 5, {
    name: "",
    projection: { kind: "azimuthal", home: { lat: 41.5, lon: -73 } },
    view: WHOLE_MAP,
  })
  assert.equal(slots.length, 6)
  assert.equal(slots[0]!.name, "Home")
  assert.equal(slots[5]!.name, "View 6")
  assert.throws(() => saveView(slots, 6, slots[0]!))
  assert.deepEqual(parseSavedViews(JSON.stringify(slots)), slots)

  const damaged = parseSavedViews(
    JSON.stringify([
      { name: "x", projection: { kind: "azimuthal", home: { lat: 95, lon: 0 } }, view: WHOLE_MAP },
      { name: "y", projection: { kind: "globe" }, view: WHOLE_MAP },
      { name: "z", projection: { kind: "mercator" }, view: { zoom: "2" } },
      null,
    ]),
  )
  assert.deepEqual(damaged, [undefined, undefined, undefined, undefined, undefined, undefined])
  assert.equal(parseSavedViews("not json").length, 6)
})
