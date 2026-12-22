import assert from "node:assert/strict"
import { test } from "node:test"

import {
  OVERLAYS,
  applyOverlays,
  arrowHead,
  dashes,
  defaultOverlaySettings,
  observationFromEvent,
  observationShapes,
  parseOverlaySettings,
} from "./overlays.ts"
import { buildStationList, describeRow, type MapObservation } from "./stations.ts"
import { EARTH_RADIUS_KM, centralAngle } from "./geo.ts"

const now = Date.parse("2026-12-20T15:00:00Z")
const min = 60_000

function obs(layer: string, id: string, ageMin: number | undefined): MapObservation {
  return {
    sourceId: id,
    layer,
    label: "K1ABC",
    locator: "FN42",
    observedAt: ageMin === undefined ? "not a time" : now - ageMin * min,
  }
}

test("every overlay starts hidden", () => {
  const s = defaultOverlaySettings()
  assert.ok(OVERLAYS.every((o) => s[o.id].visible === false))
  assert.deepEqual(applyOverlays([obs("spots", "a", 1)], s, now), [])
})

test("age limit, count limit and unknown times", () => {
  const s = defaultOverlaySettings()
  s.spots = { visible: true, maxAgeMinutes: 30, maxCount: 2 }
  s.worked = { visible: true }
  const out = applyOverlays(
    [
      obs("spots", "old", 31),
      obs("spots", "a", 5),
      obs("spots", "b", 1),
      obs("spots", "c", 10),
      obs("spots", "untimed", undefined),
      obs("worked", "w-untimed", undefined),
      obs("aprs", "hidden", 1),
    ],
    s,
    now,
  )
  assert.deepEqual(
    out.map((o) => o.sourceId),
    ["b", "a", "w-untimed"],
  )
})

test("stored settings are read tolerantly", () => {
  const s = parseOverlaySettings(
    JSON.stringify({
      spots: { visible: true, maxAgeMinutes: 10, maxCount: 50 },
      aprs: { visible: "yes", maxAgeMinutes: -5 },
      worked: { visible: true, maxAgeMinutes: null },
      unknown: { visible: true },
    }),
  )
  assert.deepEqual(s.spots, { visible: true, maxAgeMinutes: 10, maxCount: 50 })
  assert.deepEqual(s.aprs, { visible: false, maxAgeMinutes: 60, maxCount: undefined })
  assert.equal(s.worked.maxAgeMinutes, undefined)
  assert.equal("unknown" in s, false)
  assert.deepEqual(parseOverlaySettings("{"), defaultOverlaySettings())
})

test("station spot events become observations located only by grid", () => {
  const o = observationFromEvent({
    type: "spot",
    spot: { call: "K1ABC", freq_hz: 7_030_000, mode: "CW", grid: "FN42", event_id: "e1", utc_ms: now, peer: "fathom_cw" },
  })!
  assert.deepEqual(o, {
    sourceId: "e1",
    observedAt: now,
    layer: "spots",
    label: "K1ABC",
    locator: "FN42",
    frequencyHz: 7_030_000,
  })
  // A 1.1 spot: no id, no time, no grid. It stays listed, unlocated and stale.
  const old = observationFromEvent({
    type: "spot",
    spot: { call: "W1AMXY", freq_hz: 14_025_000, grid: "", peer: "fathom_cw" },
  })!
  assert.equal(old.sourceId, "spot:fathom_cw:W1AMXY:14025000:")
  assert.equal(old.locator, undefined)
  const [row] = buildStationList([old], { now })
  assert.equal(row.location.kind, "unknown")
  assert.equal(row.fresh, false)
})

test("logged contacts use utc_ms, then time_on", () => {
  const a = observationFromEvent({
    type: "qso_logged",
    qso: { call: "N0CALL", freq_hz: 7_030_000, grid: "FN31", time_on: "20261220 144500" },
  })!
  assert.equal(a.layer, "worked")
  assert.equal(a.observedAt, Date.parse("2026-12-20T14:45:00Z"))
  assert.equal(a.sourceId, "qso:N0CALL:7030000:20261220 144500")
  const bad = observationFromEvent({ type: "qso_logged", qso: { call: "N0CALL", time_on: "20261340 250000" } })!
  assert.ok(Number.isNaN(bad.observedAt as number))
  assert.equal(observationFromEvent({ type: "hello" }), undefined)
})

test("1.3 map observations keep position, prediction and source", () => {
  const o = observationFromEvent({
    type: "map_observation",
    observation: {
      event_id: "aprs-1",
      layer: "aprs",
      label: "N0CALL-9",
      source: "fathomdigital",
      utc_ms: now,
      lat: 41.5,
      lon: -73,
      precision_km: 0.02,
      freq_hz: 144_390_000,
    },
  })!
  assert.deepEqual(o, {
    sourceId: "aprs-1",
    observedAt: now,
    layer: "aprs",
    label: "N0CALL-9",
    position: { lat: 41.5, lon: -73 },
    precisionKm: 0.02,
    locator: undefined,
    frequencyHz: 144_390_000,
    source: "fathomdigital",
  })
  const pass = observationFromEvent({
    type: "map_observation",
    observation: { event_id: "sat-1", layer: "satellite", label: "AO-91", source: "fathomsatellite", locator: "FN31", predicted: true },
  })!
  assert.equal(pass.predicted, true)
  assert.equal(pass.position, undefined)
  const [row] = buildStationList([pass], { now })
  assert.equal(row.location.kind, "area")
  assert.match(describeRow(row), /^AO-91, predicted, grid FN31, .*layer satellite, from fathomsatellite$/)
  assert.equal(
    observationFromEvent({ type: "map_observation", observation: { event_id: "", layer: "aprs", label: "x", source: "y" } }),
    undefined,
  )
})

test("1.5 map observations carry a ground track and a footprint", () => {
  const o = observationFromEvent({
    type: "map_observation",
    observation: {
      event_id: "pass:25544:1",
      layer: "satellite",
      label: "ISS",
      source: "fathomsatellite",
      lat: 89,
      lon: 179,
      footprint_km: 2200,
      path: [[88, 170], [89, 179], [88, -170]],
      predicted: true,
    },
  })!
  assert.deepEqual(o.path, [
    { lat: 88, lon: 170 },
    { lat: 89, lon: 179 },
    { lat: 88, lon: -170 },
  ])
  assert.equal(o.footprintKm, 2200)

  const { path, footprint } = observationShapes(o)
  assert.equal(path.length, 3)
  // The circle over the pole stays a closed ring with every point 2200 km out.
  assert.ok(footprint && footprint.length > 100)
  assert.deepEqual(footprint[0], footprint[footprint.length - 1])
  for (const p of footprint) assert.ok(Math.abs(centralAngle(o.position!, p) * EARTH_RADIUS_KM - 2200) < 1)

  // Bad points are dropped; a footprint needs a centre and a usable radius.
  assert.deepEqual(observationShapes({ path: [{ lat: 91, lon: 0 }, { lat: 0, lon: 190 }, { lat: 0, lon: 10 }] }).path, [{ lat: 0, lon: 10 }])
  assert.equal(observationShapes({ footprintKm: 500 }).footprint, undefined)
  for (const km of [0, -1, Number.NaN, 30_000]) {
    assert.equal(observationShapes({ position: { lat: 0, lon: 0 }, footprintKm: km }).footprint, undefined)
  }
})

test("an app's own style decides the dashes and otherwise the kind of item does", () => {
  assert.deepEqual([dashes({}), dashes({ predicted: true }), dashes({}, true)], [undefined, "4 3", "1 3"])
  assert.deepEqual([dashes({ predicted: true, style: { dash: "solid" } }), dashes({ style: { dash: "dashed" } }, true)], [undefined, "4 3"])
  // The station cannot restyle or label an item.
  const o = observationFromEvent({ event: "map_observation", observation: { event_id: "a", utc_ms: now, layer: "aprs", label: "A", source: "x", text: "B", style: { width: 99 } } })
  assert.deepEqual([o?.text, o?.style], [undefined, undefined])
})

test("an arrowhead points along the end of the line", () => {
  const near = (a: { x: number; y: number }, x: number, y: number) => assert.ok(Math.hypot(a.x - x, a.y - y) < 1e-9)
  const head = arrowHead([{ x: 5, y: 5 }, { x: 0, y: 0 }, { x: 10, y: 0 }], 2)!
  near(head[1], 10, 0)
  near(head[0], 8, 1)
  near(head[2], 8, -1)
  // The last point may come twice.
  near(arrowHead([{ x: 0, y: 0 }, { x: 0, y: 9 }, { x: 0, y: 9 }], 3)![0], -1.5, 6)
  assert.equal(arrowHead([{ x: 1, y: 1 }, { x: 1, y: 1 }], 2), undefined)
  assert.equal(arrowHead([], 2), undefined)
})
