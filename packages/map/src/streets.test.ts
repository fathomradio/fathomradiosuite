import assert from "node:assert/strict"
import { test } from "node:test"

import { DEFAULT_STREETS, paintTile, parentTile, parseStreets, readTile, STREET_STYLES, streetLabels, styleNow, tileKey, tilesInView, tilesOfBox, type Painter, type StreetStyle } from "./streets.ts"
import { WHOLE_MAP } from "./view.ts"

const number = (n: number): number[] => (n < 128 ? [n] : [(n % 128) + 128, ...number(Math.floor(n / 128))])
const part = (field: number, bytes: number[]) => [...number(field * 8 + 2), ...number(bytes.length), ...bytes]
const words = (field: number, text: string) => part(field, [...new TextEncoder().encode(text)])
const zigzag = (n: number) => (n < 0 ? -2 * n - 1 : 2 * n)
/** One closed square from 10, 10 to 30, 30, or the point 10, 10. */
const square = [9, zigzag(10), zigzag(10), 26, zigzag(20), 0, 0, zigzag(20), zigzag(-20), 0, 15]
const point = [9, zigzag(10), zigzag(10)]
const layer = (name: string, kind: number, shape: number[], keys: string[], values: number[][]) =>
  part(3, [
    ...words(1, name),
    ...part(2, [...part(2, keys.flatMap((_, n) => [n, n])), 24, kind, ...part(4, shape.flatMap(number))]),
    ...keys.flatMap((key) => words(3, key)),
    ...values.flatMap((value) => part(4, value)),
    40, ...number(4096), 120, 2,
  ])
const TILE = new Uint8Array([
  ...layer("water", 3, square, ["class"], [words(1, "lake")]),
  ...layer("place", 1, point, ["class", "name:de", "name:latin", "rank"], [words(1, "city"), words(1, "Teststadt"), words(1, "Testville"), [40, 3]]),
  ...layer("poi", 1, point, ["class"], [words(1, "shop")]),
])

test("a tile gives its shapes and the names that are shown", () => {
  const tile = readTile(TILE)
  assert.deepEqual(Object.keys(tile), ["water", "place"])
  assert.deepEqual(tile.water!.features, [{ kind: 3, tags: { class: "lake" }, parts: [[10, 10, 30, 10, 30, 30, 10, 30, 10, 10]] }])
  assert.deepEqual(tile.place!.features[0]!.tags, { class: "city", "name:latin": "Testville", rank: 3 })
  assert.deepEqual(readTile(new Uint8Array()), {})
})

test("a damaged tile is refused and never hangs", () => {
  let refused = 0
  for (let n = 1; n < TILE.length; n++) {
    try {
      readTile(TILE.subarray(0, n))
    } catch {
      refused++
    }
  }
  assert.ok(refused > TILE.length / 2)
  assert.throws(() => readTile(new Uint8Array(9 << 20)), /too large/)
})

test("the tiles cover the view and wrap around the date line", () => {
  const plain = { kind: "mercator" } as const
  assert.deepEqual(tilesInView(plain, WHOLE_MAP, 512).map(tileKey), ["0/0/0"])
  assert.equal(tilesInView(plain, WHOLE_MAP, 1024).length, 4)
  const view = { center: { x: 0.3, y: -0.2 }, zoom: 64 }
  for (const projection of [plain, { kind: "mercator", centerLon: 170 } as const]) {
    for (const at of [view, { center: { x: 0.05, y: 0 }, zoom: 8 }]) {
      const tiles = tilesInView(projection, at, 700)
      assert.ok(tiles.length >= 1 && tiles.length <= 16, String(tiles.length))
      for (const [dx, dy] of [[-0.99, -0.99], [0.99, 0.99], [0, 0]]) {
        const [x, y] = [at.center.x + dx / at.zoom, at.center.y + dy / at.zoom]
        assert.ok(tiles.some((t) => x >= t.left && x <= t.left + t.size && y >= t.top && y <= t.top + t.size))
      }
      assert.ok(tiles.every((t) => t.x >= 0 && t.x < 2 ** t.z && t.y >= 0 && t.y < 2 ** t.z))
    }
  }
  const moved = tilesInView({ kind: "mercator", centerLon: 180 }, WHOLE_MAP, 1024)
  assert.deepEqual(moved.find((t) => t.x === 1 && t.y === 0)?.left, -1)
  assert.deepEqual(tilesInView({ kind: "azimuthal", home: { lat: 41.7, lon: -72.7 } } as Parameters<typeof tilesInView>[0], WHOLE_MAP, 700), [])
  const [first] = tilesInView(plain, view, 700)
  const up = parentTile(first!, 2)!
  assert.ok(up.left <= first!.left && up.left + up.size >= first!.left + first!.size && up.top <= first!.top && up.top + up.size >= first!.top + first!.size)
  assert.equal(parentTile(first!, first!.z + 1), undefined)
})

test("a box gives its tiles once each, also over the date line", () => {
  assert.deepEqual(tilesOfBox({ south: 41, north: 42, west: -73, east: -72 }, 0), [{ z: 0, x: 0, y: 0 }])
  const over = tilesOfBox({ south: -1, north: 1, west: 170, east: 190 }, 4)
  assert.deepEqual([...new Set(over.map((t) => t.x))].sort((a, b) => a - b), [0, 15])
  for (const z of [0, 3]) {
    const all = tilesOfBox({ south: -90, north: 90, west: -180, east: 180 }, z)
    assert.equal(all.length, 4 ** z)
    assert.equal(new Set(all.map(tileKey)).size, 4 ** z)
  }
})

test("every style paints a tile", () => {
  for (const style of Object.keys(STREET_STYLES) as StreetStyle[]) {
    const fills: unknown[] = []
    const nothing = () => {}
    const to = { fillStyle: "", strokeStyle: "", lineWidth: 0, lineJoin: "round", lineCap: "round", fillRect: nothing, beginPath: nothing, moveTo: nothing, lineTo: nothing, stroke: nothing, setLineDash: nothing, fill() { fills.push(this.fillStyle) } }
    paintTile(to as unknown as Painter, readTile(TILE), style, 256, 2)
    assert.ok(fills.includes(STREET_STYLES[style].water))
  }
})

test("names do not lie on each other", () => {
  const tile = readTile(TILE)
  const at = { z: 0, x: 0, y: 0, left: -1, top: -1, size: 2 }
  assert.deepEqual(streetLabels([{ at, tile }, { at, tile }], WHOLE_MAP, 700).map((l) => l.name), ["Testville"])
  assert.deepEqual(streetLabels([{ at, tile }], { center: { x: 0.5, y: 0.5 }, zoom: 4 }, 700), [])
})

test("the choice is off until turned on, and night needs a home", () => {
  for (const json of [null, "", "[1", "7", '{"on":"yes","style":"toString","brightness":"x"}']) assert.deepEqual(parseStreets(json), DEFAULT_STREETS)
  assert.equal(DEFAULT_STREETS.on, false)
  const choice = { ...DEFAULT_STREETS, atNight: true, brightness: 0.6 }
  assert.deepEqual(parseStreets(JSON.stringify(choice)), choice)
  assert.equal(parseStreets('{"brightness":90}').brightness, 1.5)
  const home = { lat: 41.7, lon: -72.7 }
  assert.equal(styleNow(choice, home, new Date("2027-01-01T05:00:00Z")), "dark")
  assert.equal(styleNow(choice, home, new Date("2027-01-01T17:00:00Z")), "day")
  assert.equal(styleNow(choice, undefined, new Date("2027-01-01T05:00:00Z")), "day")
  assert.equal(styleNow({ ...choice, atNight: false }, home, new Date("2027-01-01T05:00:00Z")), "day")
})
