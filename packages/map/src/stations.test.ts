import assert from "node:assert/strict"
import { test } from "node:test"

import {
  buildStationList,
  describeRow,
  formatAge,
  formatBearing,
  formatDistance,
  locate,
  nextIndex,
  observationTime,
  type MapObservation,
} from "./stations.ts"

const NOW = Date.parse("2026-12-19T12:00:00Z")
const HOME = { lat: 41.5, lon: -73 } // centre of FN31

const spot = (overrides: Partial<MapObservation>): MapObservation => ({
  sourceId: "s1",
  observedAt: "2026-12-19T11:58:00Z",
  layer: "cw-spots",
  label: "K1ABC",
  ...overrides,
})

test("a locator is an area and a reported position is a point", () => {
  const area = locate({ locator: "fn31pr" })
  assert.equal(area.kind, "area")
  assert.equal(area.kind === "area" && area.locator, "FN31pr")

  const point = locate({ position: { lat: 41.7, lon: -72.7 }, precisionKm: 0.5, locator: "FN31" })
  assert.deepEqual(point, { kind: "point", position: { lat: 41.7, lon: -72.7 }, precisionKm: 0.5 })

  // An invalid coordinate falls back to the locator rather than being guessed at.
  assert.equal(locate({ position: { lat: 95, lon: 0 }, locator: "FN31" }).kind, "area")
  assert.equal(locate({ position: { lat: Number.NaN, lon: 0 } }).kind, "unknown")
  assert.equal(locate({ locator: "K1ABC" }).kind, "unknown")
  assert.equal(locate({}).kind, "unknown")
  assert.deepEqual(locate({ position: { lat: 0, lon: 180 } }), { kind: "point", position: { lat: 0, lon: -180 } })
})

test("observation times need a zone", () => {
  assert.equal(observationTime("2026-12-19T11:58:00Z"), Date.parse("2026-12-19T11:58:00Z"))
  assert.equal(observationTime("2026-12-19T06:58:00-05:00"), Date.parse("2026-12-19T11:58:00Z"))
  assert.equal(observationTime("2026-12-19T11:58:00"), undefined)
  assert.equal(observationTime("yesterday"), undefined)
  assert.equal(observationTime(NOW), NOW)
  assert.equal(observationTime(new Date(Number.NaN)), undefined)
  assert.equal(observationTime(Number.POSITIVE_INFINITY), undefined)
})

test("the list keeps the newest report per source and puts unknown locations last", () => {
  const rows = buildStationList(
    [
      spot({ sourceId: "a", label: "W1AMXY", locator: "FN31aa", observedAt: "2026-12-19T11:50:00Z" }),
      spot({ sourceId: "a", label: "W1AMXY", position: { lat: 43.5, lon: -73 }, observedAt: "2026-12-19T11:55:00Z" }),
      spot({ sourceId: "a", label: "W1AMXY", locator: "FN31xx", observedAt: "2026-12-19T11:40:00Z" }),
      spot({ sourceId: "b", label: "K1AMXT", locator: "FN31" }),
      spot({ sourceId: "c", label: "N0CALL" }),
      spot({ sourceId: "d", label: "K1ABC", position: { lat: 10, lon: 10 } }),
      spot({ sourceId: "a", layer: "worked", label: "W1AMXY", locator: "FN31pr" }),
    ],
    { home: HOME, now: NOW },
  )
  assert.deepEqual(
    rows.map((row) => [row.observation.layer, row.observation.sourceId]),
    [
      ["cw-spots", "b"],
      ["worked", "a"],
      ["cw-spots", "a"],
      ["cw-spots", "d"],
      ["cw-spots", "c"],
    ],
  )
  const newest = rows.find((row) => row.key === "cw-spots\u0000a")!
  assert.deepEqual(newest.location, { kind: "point", position: { lat: 43.5, lon: -73 } })
  const here = rows[0]!
  assert.equal(here.distanceKm, 0)
  assert.equal(here.bearing, undefined)
  assert.equal(here.bearingUndefined, "coincident")
  const unknown = rows.at(-1)!
  assert.equal(unknown.location.kind, "unknown")
  assert.equal(unknown.distanceKm, undefined)
  // Due north of the FN31 centre, 2° of latitude away.
  assert.ok(Math.abs(newest.bearing! - 0) < 1e-9)
  assert.ok(Math.abs(newest.distanceKm! - (2 * Math.PI * 6371.0088 * 2) / 360) < 1e-6)
})

test("age and freshness come from the caller's clock", () => {
  const rows = buildStationList(
    [
      spot({ sourceId: "new", observedAt: "2026-12-19T11:59:30Z" }),
      spot({ sourceId: "old", observedAt: "2026-12-19T10:00:00Z" }),
      spot({ sourceId: "future", observedAt: "2026-12-19T12:00:05Z" }),
      spot({ sourceId: "local", observedAt: "2026-12-19T11:59:00" }),
    ],
    { now: NOW, freshSeconds: 600 },
  )
  const by = (id: string) => rows.find((row) => row.observation.sourceId === id)!
  assert.equal(by("new").ageSeconds, 30)
  assert.equal(by("new").fresh, true)
  assert.equal(by("old").fresh, false)
  assert.equal(by("future").ageSeconds, 0)
  assert.equal(by("local").observedAt, undefined)
  assert.equal(by("local").fresh, false)
  assert.equal(by("new").distanceKm, undefined, "no home, no range")
})

test("hidden layers are left out", () => {
  const rows = buildStationList([spot({ layer: "aprs" }), spot({ layer: "cw-spots" })], {
    now: NOW,
    hiddenLayers: new Set(["aprs"]),
  })
  assert.deepEqual(rows.map((row) => row.observation.layer), ["cw-spots"])
})

test("rows describe themselves in words", () => {
  const [located, unknown] = buildStationList(
    [
      spot({ sourceId: "a", locator: "FN31ax", frequencyHz: 7_030_000, predicted: true }),
      spot({ sourceId: "b", label: "N0CALL", observedAt: "2026-12-19T09:00:00Z" }),
    ],
    { home: HOME, now: NOW },
  ) as [ReturnType<typeof buildStationList>[number], ReturnType<typeof buildStationList>[number]]
  const text = describeRow(located)
  assert.match(text, /^K1ABC, predicted, grid FN31ax, \d+ km, bearing \d{3}°, 7030\.0 kHz, 2 min ago, layer cw-spots$/)
  assert.equal(describeRow(unknown), "N0CALL, location unknown, stale, 3 h, layer cw-spots")
})

test("formatting is unit-aware and never empty", () => {
  assert.equal(formatDistance(undefined), "—")
  assert.equal(formatDistance(1234.4), "1,234 km")
  assert.equal(formatDistance(1609.344, "mi"), "1,000 mi")
  assert.equal(formatBearing(7.4), "007°")
  assert.equal(formatBearing(359.6), "000°")
  assert.equal(formatBearing(undefined, "coincident"), "here")
  assert.equal(formatBearing(undefined, "antipodal"), "any (antipode)")
  assert.equal(formatBearing(undefined), "—")
  assert.equal(formatAge(undefined), "unknown age")
  assert.equal(formatAge(59.9), "59 s")
  assert.equal(formatAge(3599), "59 min")
  assert.equal(formatAge(7200), "2 h")
  assert.equal(formatAge(200_000), "2 d")
})

test("list keys move within bounds", () => {
  assert.equal(nextIndex(-1, "ArrowDown", 5), 0)
  assert.equal(nextIndex(-1, "ArrowUp", 5), 4)
  assert.equal(nextIndex(4, "ArrowDown", 5), 4)
  assert.equal(nextIndex(0, "ArrowUp", 5), 0)
  assert.equal(nextIndex(2, "Home", 5), 0)
  assert.equal(nextIndex(2, "End", 5), 4)
  assert.equal(nextIndex(1, "PageDown", 30), 11)
  assert.equal(nextIndex(25, "PageDown", 30), 29)
  assert.equal(nextIndex(5, "PageUp", 30), 0)
  assert.equal(nextIndex(-1, "PageDown", 30), 10)
  assert.equal(nextIndex(0, "Tab", 5), undefined)
  assert.equal(nextIndex(0, "ArrowDown", 0), undefined)
})
