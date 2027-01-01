import assert from "node:assert/strict"
import { test } from "node:test"

import { DEFAULT_RELIEF, isFromSpace, levelColors, metersOf, paintRelief, parseRelief, RELIEF_STYLES, reliefNow, type Pictures, type Raster, type ReliefStyle } from "./relief.ts"
import type { Projection } from "./projection.ts"
import { WHOLE_MAP } from "./view.ts"

const raster = (channels: number, at: (lat: number, lon: number) => number[]): Raster => {
  const [width, height] = [360, 180]
  return { width, height, channels, data: new Uint8Array(Array.from({ length: height }, (_, r) => Array.from({ length: width }, (_, c) => at(89.5 - r, c - 179.5))).flat(2)) }
}
/** Land in the east, sea in the west, flat. */
const halves: Pictures = { heights: raster(1, (_, lon) => [lon > 0 ? 180 : 60]), light: raster(1, () => [128]) }
const isLand = (rgba: ArrayLike<number>, n: number, style: ReliefStyle) => {
  const want = levelColors(style).slice(180 * 3, 180 * 3 + 3)
  return [0, 1, 2].every((c) => Math.abs(rgba[n * 4 + c]! - want[c]!) <= 1)
}

test("a level is a height, and the coast is between two levels", () => {
  assert.deepEqual([metersOf(128), metersOf(255), metersOf(0)].map((m) => m + 0), [0, 8000, -10000])
  assert.ok(metersOf(127) + 0 === 0 && metersOf(100) < 0 && metersOf(150) > 0)
  for (const style of Object.keys(RELIEF_STYLES) as ReliefStyle[]) {
    if (isFromSpace(style)) continue
    const colors = levelColors(style)
    assert.ok(colors.every((c) => c >= 0 && c <= 255), style)
    assert.notDeepEqual(colors.slice(127 * 3, 128 * 3), colors.slice(128 * 3, 129 * 3), style)
  }
})

test("land and sea are where they belong on each map", () => {
  const size = 40
  const plain = paintRelief(halves, "atlas", { kind: "mercator" }, WHOLE_MAP, size)
  const row = 20 * size
  assert.ok(isLand(plain, row + 30, "atlas") && !isLand(plain, row + 10, "atlas"))
  const moved = paintRelief(halves, "atlas", { kind: "mercator", centerLon: 180 }, WHOLE_MAP, size)
  assert.ok(isLand(moved, row + 10, "atlas") && !isLand(moved, row + 30, "atlas"))
  const near = paintRelief(halves, "atlas", { kind: "mercator" }, { center: { x: 0.5, y: 0 }, zoom: 8 }, size)
  assert.ok(Array.from({ length: size * size }, (_, n) => n).every((n) => isLand(near, n, "atlas")))
  const round = paintRelief(halves, "dark", { kind: "azimuthal", home: { lat: 0, lon: 0 } } as Projection, WHOLE_MAP, size)
  assert.ok(isLand(round, row + 30, "dark") && !isLand(round, row + 10, "dark"))
  assert.equal(round[3], 0)
  assert.equal(round[row * 4 + 30 * 4 + 3], 255)
})

test("the picture from space keeps its colors, and the dark one is darker", () => {
  const earth: Pictures = { earth: raster(3, () => [40, 80, 160]) }
  const at = (style: ReliefStyle) => [...paintRelief(earth, style, { kind: "mercator" }, WHOLE_MAP, 4).slice(0, 4)]
  assert.deepEqual(at("earth"), [40, 80, 160, 255])
  assert.ok(at("earthDark")[2]! < 80)
})

test("the choice is off until turned on, and night needs a home", () => {
  for (const json of [null, "", "[1", "7", '{"on":"yes","style":"toString"}']) assert.deepEqual(parseRelief(json), DEFAULT_RELIEF)
  const choice = { ...DEFAULT_RELIEF, on: true, atNight: true, style: "earth" as const, brightness: 0.5 }
  assert.deepEqual(parseRelief(JSON.stringify(choice)), choice)
  const night = new Date("2027-01-01T05:00:00Z")
  assert.equal(reliefNow(choice, { lat: 41.7, lon: -72.7 }, night), "dark")
  assert.equal(reliefNow(choice, undefined, night), "earth")
})
