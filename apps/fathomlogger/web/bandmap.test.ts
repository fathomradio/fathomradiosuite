import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { test } from "node:test"

import { BANDS, LABEL_PX, bandOf, mapHeight, onBand, placeHz, placeLabels, ticks } from "./bandmap.ts"
import type { SpotRow } from "./bus.ts"

const spot = (call: string, freqHz: number, heardMs = 0): SpotRow => ({
  call, freqHz, heardMs, mhz: "", band: bandOf(freqHz), mode: "CW", sources: ["suite"], reporter: "N0CALL", comment: "", dupe: false, needs: [], activations: [],
})

test("band edges are the logbook's", () => {
  const rust = readFileSync("crates/fathomlogger-core/src/band.rs", "utf8")
  const tokens = new Map([...rust.split("fn cabrillo_name")[0].matchAll(/Self::(\w+) => "([\w.]+)"/g)].map((m) => [m[1], m[2]]))
  const ranges = [...rust.matchAll(/Self::(\w+) => \(([\d_]+), ([\d_]+)\)/g)].map((m) => [
    tokens.get(m[1]),
    [m[2], m[3]].map((n) => Number(n.replaceAll("_", ""))),
  ])
  assert.equal(ranges.length, 27)
  assert.deepEqual(Object.fromEntries(ranges), BANDS)
})

test("one band is shown low to high", () => {
  const spots = [spot("K1ABC", 14_060_000), spot("W1AMXY", 7_030_000), spot("K1AMXT", 14_025_000), spot("N0CALL", 14_060_000, 9)]
  assert.deepEqual(onBand(spots, "20M").map((s) => s.call), ["K1AMXT", "N0CALL", "K1ABC"])
  assert.equal(bandOf(14_350_000), "20M")
  assert.equal(bandOf(13_999_999), null)
  assert.equal(bandOf(null), null)
})

test("the scale runs from edge to edge", () => {
  assert.equal(placeHz(14_000_000, "20M", 480), LABEL_PX / 2)
  assert.equal(placeHz(14_350_000, "20M", 480), 480 - LABEL_PX / 2)
  assert.equal(placeHz(14_175_000, "20M", 480), 240)
})

test("labels never cover each other, keep their order and stay inside", () => {
  const height = mapHeight(1, 23)
  for (const places of [
    [],
    [100],
    [100, 100, 100],
    [100, 101, 119, 300],
    [height - 10, height - 10, height - 10],
    Array.from({ length: 23 }, () => height - 10),
    Array.from({ length: 23 }, (_, i) => 10 + i),
  ]) {
    const labels = placeLabels(places, height)
    assert.equal(labels.length, places.length)
    labels.forEach((y, i) => {
      assert.ok(y >= LABEL_PX / 2 && y <= height - LABEL_PX / 2, `${y} is outside`)
      if (i) assert.ok(y - labels[i - 1] >= LABEL_PX - 1e-9, `${labels} overlap`)
    })
  }
  // With room, a label sits exactly at its frequency.
  assert.deepEqual(placeLabels([50, 200], height), [50, 200])
  // A crowd is centred on its frequencies.
  assert.deepEqual(placeLabels([200, 200, 200], height), [180, 200, 220])
  assert.deepEqual(placeLabels([200, 201, 300], height), [190.5, 210.5, 300])
  // A crowd makes the map taller instead of dropping anyone.
  assert.equal(mapHeight(1, 200), 201 * LABEL_PX)
  assert.equal(mapHeight(4, 200), 4020)
})

test("every band gets a few round marks at every zoom", () => {
  for (const [band, [low, high]] of Object.entries(BANDS)) {
    for (const zoom of [1, 2, 4, 8]) {
      const height = mapHeight(zoom, 0)
      const marks = ticks(band, height)
      assert.ok(marks.length >= 3 && marks.length <= height / LABEL_PX, `${band} at ${zoom}: ${marks.length}`)
      assert.ok(marks.every((hz) => hz >= low && hz <= high && hz % 1_000 === 0))
    }
  }
  assert.deepEqual(ticks("20M", 480).slice(0, 3), [14_000_000, 14_050_000, 14_100_000])
})
