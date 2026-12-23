import assert from "node:assert/strict"
import { test } from "node:test"

import {
  MAX_ZOOM,
  WHOLE_MAP,
  clampView,
  fitView,
  gestureView,
  keyMove,
  panBy,
  parseSavedViews,
  saveView,
  viewBox,
  viewToMap,
  zoomAt,
  type ViewState,
} from "./view.ts"
import type { LatLon } from "./geo.ts"
import { project } from "./projection.ts"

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

test("drag keeps the grabbed point under the pointer", () => {
  const start = { zoom: 4, center: { x: 0.2, y: -0.1 } }
  const grabbed = viewToMap(start, 0.3, 0.6)
  const moved = gestureView(start, [{ x: 0.3, y: 0.6 }], [{ x: 0.5, y: 0.4 }])
  assert.equal(moved.zoom, 4)
  const under = viewToMap(moved, 0.5, 0.4)
  assert.ok(Math.abs(under.x - grabbed.x) < 1e-12 && Math.abs(under.y - grabbed.y) < 1e-12)
  // No movement, no change; the whole map cannot be dragged off.
  assert.deepEqual(gestureView(start, [{ x: 0.3, y: 0.6 }], [{ x: 0.3, y: 0.6 }]), clampView(start))
  assert.deepEqual(gestureView(WHOLE_MAP, [{ x: 0.5, y: 0.5 }], [{ x: 0.9, y: 0.1 }]), WHOLE_MAP)
})

test("pinch zooms about the midpoint and stays in range", () => {
  const start = { zoom: 2, center: { x: 0, y: 0 } }
  const from = [
    { x: 0.4, y: 0.5 },
    { x: 0.6, y: 0.5 },
  ]
  const to = [
    { x: 0.3, y: 0.5 },
    { x: 0.7, y: 0.5 },
  ]
  const held = viewToMap(start, 0.5, 0.5)
  const zoomed = gestureView(start, from, to)
  assert.ok(Math.abs(zoomed.zoom - 4) < 1e-12)
  const under = viewToMap(zoomed, 0.5, 0.5)
  assert.ok(Math.abs(under.x - held.x) < 1e-12 && Math.abs(under.y - held.y) < 1e-12)
  // Pinching in past the whole map stops at zoom 1; past the limit at MAX_ZOOM.
  assert.equal(gestureView(start, to, from).zoom, 1)
  assert.equal(gestureView({ zoom: MAX_ZOOM - 10, center: { x: 0, y: 0 } }, from, to).zoom, MAX_ZOOM)
  // Two fingers on one spot, or three fingers, change nothing.
  const same = [from[0], from[0]]
  assert.equal(gestureView(start, same, to).zoom, 2)
  assert.deepEqual(gestureView(start, [...from, from[0]], [...to, to[0]]), start)
})

test("a view fits what it is given, and no closer than asked", () => {
  const at = (view: ViewState, p: LatLon) => {
    const q = project({ kind: "mercator" }, p)!
    return Math.max(Math.abs(q.x - view.center.x), Math.abs(q.y - view.center.y)) * view.zoom
  }
  const places = [{ lat: 41, lon: -73 }, { lat: 52, lon: 5 }, { lat: 20, lon: -10 }]
  const view = fitView({ kind: "mercator" }, places)!
  for (const p of places) assert.ok(at(view, p) <= 0.8 + 1e-9, "inside, with room")
  assert.ok(places.some((p) => at(view, p) > 0.79), "as close as it can be")
  assert.equal(fitView({ kind: "mercator" }, [places[0]!], 32)!.zoom, 32)
  assert.equal(fitView({ kind: "mercator" }, []), undefined)
  assert.equal(fitView({ kind: "mercator" }, [{ lat: NaN, lon: 0 }]), undefined)
})
