import assert from "node:assert/strict"
import { test } from "node:test"

import { coastlines } from "./coastline.ts"
import { projectLine } from "./projection.ts"

test("bundled coastlines decode", () => {
  const lines = coastlines()
  assert.equal(lines.length, 134)
  assert.equal(
    lines.reduce((n, l) => n + l.length, 0),
    5128,
  )
  assert.deepEqual(lines[0][0], { lat: -78.6, lon: -163.71 })
  for (const line of lines) {
    for (const p of line) assert.ok(Math.abs(p.lat) <= 90 && Math.abs(p.lon) <= 180, JSON.stringify(p))
  }
  assert.equal(coastlines(), lines, "decoded once")
})

test("coastlines project in both views", () => {
  const home = { lat: 41.5, lon: -73 }
  for (const projection of [{ kind: "mercator" } as const, { kind: "azimuthal", home } as const]) {
    const runs = coastlines().flatMap((l) => projectLine(projection, l))
    assert.ok(runs.length >= 134)
  }
})
