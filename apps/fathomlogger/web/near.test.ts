import assert from "node:assert/strict"
import { test } from "node:test"

import type { NearRow } from "./api.ts"
import { maybeAlso, placeHistory, placeMarks, readPlaces, withPlace } from "./near.ts"

const at = (reference: string, km: number, more: Partial<NearRow> = {}): NearRow => ({ reference, name: "Example", area: "US-CT", grid: null, altM: null, points: null, bonus: null, activations: null, hunted: null, closed: false, lat: 41.5, lon: -72.5, km, days: 0, worked: 0, ...more })

test("parks add up, and a summit stands alone", () => {
  assert.equal(withPlace("us-9998", "US-9999", true), "US-9998,US-9999")
  assert.equal(withPlace("US-9998,US-9999", "US-9998", false), "US-9999")
  assert.equal(withPlace("US-9998", "W1/AA-001", true), "W1/AA-001")
  assert.equal(withPlace("W1/AA-001", "US-9998", true), "US-9998")
})

test("a second park is offered only from a park and only nearby", () => {
  const rows = [at("US-9998", 1), at("US-9999", 4), at("W1/AA-001", 2), at("US-9997", 30)]
  assert.deepEqual(maybeAlso(rows, "US-9998").map((p) => p.reference), ["US-9999"])
  assert.deepEqual([maybeAlso(rows, ""), maybeAlso(rows, "W1/AA-001")], [[], []])
})

test("the history and the mark say what the log has", () => {
  assert.equal(placeHistory({ days: 0, worked: 0 }), "not in your log")
  assert.equal(placeHistory({ days: 2, worked: 1 }), "activated on 2 days, worked once")
  assert.deepEqual(placeMarks([at("US-9998", 1), at("US-9999", 1, { days: 1 })], 0).map((m) => m.style), [{ hollow: true }, {}])
  assert.deepEqual([readPlaces({ getItem: () => "50", setItem: () => {} }), readPlaces({ getItem: () => "51", setItem: () => {} })], [50, 0])
})
