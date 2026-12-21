import assert from "node:assert/strict"
import { test } from "node:test"

import { parseLocator, type LatLon } from "./geo.ts"
import {
  buildCells,
  cellHalves,
  cellPaint,
  describeCell,
  inspectCell,
  observationStatus,
  CELL_COLORS,
  DEFAULT_CELL_STYLE,
} from "./cells.ts"
import type { MapObservation } from "./stations.ts"

const NOW = Date.parse("2026-12-21T12:00:00Z")
const ago = (minutes: number) => new Date(NOW - minutes * 60_000).toISOString()
const HOME: LatLon = parseLocator("FN31pr")!.center

const obs = (o: Partial<MapObservation> & Pick<MapObservation, "sourceId" | "layer" | "label">): MapObservation => ({
  observedAt: ago(1),
  ...o,
})

test("a cell keeps its log and live status apart and splits when both apply", () => {
  const cells = buildCells(
    [
      obs({ sourceId: "q1", layer: "worked", label: "K1ABC", locator: "FN42", observedAt: ago(60 * 24 * 30) }),
      obs({ sourceId: "q2", layer: "worked", label: "W1AMXY", locator: "FN42aa", confirmed: true }),
      obs({ sourceId: "s1", layer: "spots", label: "K1AMXT", locator: "FN42", traffic: "cq", observedAt: ago(3) }),
      obs({ sourceId: "s2", layer: "spots", label: "N0CALL", locator: "EM10", traffic: "dx" }),
    ],
    { now: NOW, home: HOME },
  )
  const fn42 = cells.find((c) => c.locator === "FN42")!
  assert.equal(fn42.log, "confirmed", "confirmed beats worked")
  assert.equal(fn42.live, "cq")
  assert.equal(fn42.split, true)
  assert.equal(fn42.stations.length, 3)
  assert.deepEqual(
    fn42.stations.map((s) => s.label),
    ["W1AMXY", "K1AMXT", "K1ABC"],
    "newest first",
  )
  const em10 = cells.find((c) => c.locator === "EM10")!
  assert.equal(em10.split, false)
  assert.equal(em10.live, "dx")
  const home = cells.find((c) => c.home)!
  assert.equal(home.locator, "FN31")
  assert.equal(home.stations.length, 0)
})

test("the modes show the log, live traffic or both", () => {
  const input = [
    obs({ sourceId: "q", layer: "worked", label: "K1ABC", locator: "FN42" }),
    obs({ sourceId: "s", layer: "spots", label: "K1AMXT", locator: "FN42", traffic: "own" }),
  ]
  const log = buildCells(input, { now: NOW, mode: "log" })[0]!
  assert.equal(log.log, "worked")
  assert.equal(log.live, undefined)
  const live = buildCells(input, { now: NOW, mode: "live" })[0]!
  assert.equal(live.log, undefined)
  assert.equal(live.live, "own")
  assert.equal(buildCells(input, { now: NOW })[0]!.split, true)
})

test("live status follows precedence and fades to the floor at the horizon", () => {
  const cells = buildCells(
    [
      obs({ sourceId: "a", layer: "spots", label: "N0CALL", locator: "JJ00", traffic: "conversation", observedAt: ago(1) }),
      obs({ sourceId: "b", layer: "spots", label: "K1ABC", locator: "JJ00", traffic: "directed-cq", observedAt: ago(10) }),
      obs({ sourceId: "c", layer: "spots", label: "K1AMXT", locator: "AA00", traffic: "cq", observedAt: ago(15) }),
      obs({ sourceId: "d", layer: "spots", label: "W1AMXY", locator: "RR99", traffic: "cq", observedAt: ago(16) }),
      obs({ sourceId: "e", layer: "spots", label: "N0CALL", locator: "RR98", traffic: "cq", observedAt: "2026-12-21 11:59" }),
    ],
    { now: NOW, liveHorizonSeconds: 900, minFade: 0.2 },
  )
  const jj = cells.find((c) => c.locator === "JJ00")!
  assert.equal(jj.live, "directed-cq")
  assert.equal(jj.liveAgeSeconds, 60, "age of the newest")
  assert.ok(Math.abs(jj.liveFade! - (0.2 + 0.8 * (14 / 15))) < 1e-9)
  assert.ok(Math.abs(cells.find((c) => c.locator === "AA00")!.liveFade! - 0.2) < 1e-9)
  assert.equal(cells.find((c) => c.locator === "RR99"), undefined, "past the horizon")
  assert.equal(cells.find((c) => c.locator === "RR98"), undefined, "a time without a zone is unreadable")
})

test("precision is never invented and a point lands in its containing cell", () => {
  const cells = buildCells(
    [
      obs({ sourceId: "f", layer: "worked", label: "K1ABC", locator: "FN" }),
      obs({ sourceId: "p", layer: "worked", label: "K1AMXT", position: { lat: 41.7, lon: -72.7 } }),
      obs({ sourceId: "x", layer: "worked", label: "W1AMXY", locator: "FN31pr" }),
      obs({ sourceId: "n", layer: "worked", label: "N0CALL" }),
      obs({ sourceId: "z", layer: "worked", label: "N0CALL", locator: "N0CALL" }),
    ],
    { now: NOW, precision: 4 },
  )
  assert.deepEqual(
    cells.map((c) => c.locator),
    ["FN", "FN31"],
  )
  const field = cells.find((c) => c.locator === "FN")!
  assert.equal(field.precision, 2)
  assert.equal(field.stations[0]!.precision, 2)
  const square = cells.find((c) => c.locator === "FN31")!
  assert.deepEqual(square.stations.map((s) => s.precision).sort(), [6, "point"].sort())
  const subsquares = buildCells([obs({ sourceId: "x", layer: "worked", label: "W1AMXY", locator: "FN31pr" })], {
    now: NOW,
    precision: 6,
  })
  assert.equal(subsquares[0]!.locator, "FN31pr")
})

test("cells near the date line and poles keep their bounds", () => {
  const cells = buildCells(
    [
      obs({ sourceId: "w", layer: "worked", label: "K1ABC", position: { lat: 0.5, lon: 179.9 } }),
      obs({ sourceId: "e", layer: "worked", label: "K1AMXT", position: { lat: 0.5, lon: -179.9 } }),
      obs({ sourceId: "n", layer: "worked", label: "W1AMXY", locator: "RR99" }),
    ],
    { now: NOW },
  )
  assert.deepEqual(
    cells.map((c) => [c.locator, c.bounds.west, c.bounds.east]),
    [
      ["AJ00", -180, -178],
      ["RJ90", 178, 180],
      ["RR99", 178, 180],
    ],
  )
  assert.equal(cells.find((c) => c.locator === "RR99")!.bounds.north, 90)
})

test("only log layers and marked traffic count, and one report counts once", () => {
  assert.equal(observationStatus(obs({ sourceId: "a", layer: "aprs", label: "N0CALL" })), undefined)
  assert.equal(observationStatus(obs({ sourceId: "a", layer: "club-log", label: "N0CALL" }), ["club-log"]), "worked")
  const twice = buildCells(
    [
      obs({ sourceId: "a", layer: "worked", label: "K1ABC", locator: "FN42" }),
      obs({ sourceId: "a", layer: "worked", label: "K1ABC", locator: "FN42" }),
    ],
    { now: NOW },
  )
  assert.equal(twice[0]!.stations.length, 1)
  // The newest report wins whatever order the reports arrive in.
  const moved = buildCells(
    [
      obs({ sourceId: "b", layer: "spots", label: "K1AMXT", locator: "EM10", traffic: "cq", observedAt: ago(1) }),
      obs({ sourceId: "b", layer: "spots", label: "K1AMXT", locator: "FN42", traffic: "cq", observedAt: ago(5) }),
    ],
    { now: NOW },
  )
  assert.deepEqual(
    moved.map((cell) => cell.locator),
    ["EM10"],
  )
})

test("paint splits a mixed cell, fades live traffic and keeps fill apart from the grid", () => {
  const [cell] = buildCells(
    [
      obs({ sourceId: "q", layer: "worked", label: "K1ABC", locator: "FN42" }),
      obs({ sourceId: "s", layer: "spots", label: "K1AMXT", locator: "FN42", traffic: "cq", observedAt: ago(15) }),
    ],
    { now: NOW, minFade: 0.5 },
  )
  const paint = cellPaint(cell!, { ...DEFAULT_CELL_STYLE, fillOpacity: 0.4, gridOpacity: 0.1 })
  assert.equal(paint.whole, undefined)
  assert.deepEqual(paint.log, { color: CELL_COLORS.worked, opacity: 0.4 })
  assert.equal(paint.live!.color, CELL_COLORS.cq)
  assert.ok(Math.abs(paint.live!.opacity - 0.2) < 1e-9)

  const halves = cellHalves({ south: 0, west: 0, north: 1, east: 2 })
  assert.deepEqual(halves.log.slice(0, 3), [
    { lat: 0, lon: 0 },
    { lat: 0, lon: 2 },
    { lat: 1, lon: 0 },
  ])
  assert.deepEqual(halves.live.slice(0, 3), [
    { lat: 1, lon: 2 },
    { lat: 1, lon: 0 },
    { lat: 0, lon: 2 },
  ])
})

test("an empty cell can be inspected and a populated one finds its stations", () => {
  const cells = buildCells([obs({ sourceId: "f", layer: "worked", label: "K1ABC", locator: "FN" })], { now: NOW })
  const empty = inspectCell("JJ00", cells, { home: HOME })!
  assert.equal(empty.cell, undefined)
  assert.equal(empty.locator, "JJ00")
  assert.deepEqual(empty.center, { lat: 0.5, lon: 1 })
  assert.ok(empty.distanceKm! > 5000 && empty.bearing! > 0)
  // A coarser populated cell holds the square inspected.
  const inside = inspectCell({ lat: 41.7, lon: -72.7 }, cells, { home: HOME })!
  assert.equal(inside.locator, "FN31")
  assert.equal(inside.cell!.locator, "FN")
  assert.equal(inspectCell("K1ABC", cells), undefined)
  assert.equal(inspectCell("FN31pr12", cells)!.locator, "FN31pr")
})

test("the spoken description names every status without colour", () => {
  const [cell] = buildCells(
    [
      obs({ sourceId: "q", layer: "worked", label: "K1ABC", locator: "FN31", confirmed: true }),
      obs({ sourceId: "s", layer: "spots", label: "K1AMXT", locator: "FN31", traffic: "directed-cq", observedAt: ago(2) }),
    ],
    { now: NOW, home: HOME },
  )
  assert.equal(
    describeCell(cell!),
    "grid FN31, home, confirmed, directed CQ 2 min ago, 2 stations: K1ABC, K1AMXT",
  )
})
