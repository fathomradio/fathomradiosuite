import assert from "node:assert/strict"
import { test } from "node:test"

import { byRank, groupMarkers } from "./groups.ts"
import { buildStationList, type MapObservation } from "./stations.ts"

const MERCATOR = { kind: "mercator" } as const
const now = 1_000_000_000_000
const at = (label: string, lat: number, lon: number, part: Partial<MapObservation> = {}): MapObservation => ({ sourceId: label, label, layer: "spots", observedAt: now, position: { lat, lon }, ...part })
const list = (...all: MapObservation[]) => buildStationList(all, { now })
const names = (rows: { observation: MapObservation }[]) => rows.map((r) => r.observation.label)

test("near markers of one kind are one, led by rank and then by age", () => {
  const rows = list(at("K1ABC", 41, -73, { rank: 1 }), at("K1ABD", 41.1, -73, { rank: 3, observedAt: now - 9e5 }), at("W1AMXT", 41, -73.1, { rank: 1, observedAt: now - 5e5 }), at("K1AMXY", 10, 20))
  const [group, ...none] = groupMarkers(rows, MERCATOR, 0.01, () => "one")
  assert.equal(none.length, 0)
  assert.deepEqual(names(group!.rows), ["K1ABD", "K1ABC", "W1AMXT"])
  assert.equal(group!.top.observation.label, "K1ABD")
  // Closer in, they stand apart.
  assert.deepEqual(groupMarkers(rows, MERCATOR, 0.0001, () => "one"), [])
  assert.deepEqual(names(byRank(rows)).at(-1), "K1ABD")
})

test("other entities, and markers with none or no place, stand alone", () => {
  const rows = list(at("K1ABC", 41, -73), at("K1ABD", 41, -73), { sourceId: "x", label: "W1AMXT", layer: "spots", observedAt: now })
  assert.deepEqual(groupMarkers(rows, MERCATOR, 0.01, (r) => r.observation.label), [])
  assert.deepEqual(groupMarkers(rows, MERCATOR, 0.01, () => undefined), [])
  assert.deepEqual(names(groupMarkers(rows, MERCATOR, 0.01, () => "one")[0]!.rows).sort(), ["K1ABC", "K1ABD"])
})
