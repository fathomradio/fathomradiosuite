import assert from "node:assert/strict"
import { test } from "node:test"

import { change, drop, dropAt, inPlace, moved, panelSet, resize, shift, walk } from "./panels.ts"

const SET = panelSet("some.app", [
  { id: "map", name: "Map", place: "middle", shown: true },
  { id: "log", name: "Log", place: "middle", shown: true },
  { id: "spots", name: "Spots", place: "right", shown: true },
  { id: "text", name: "Text", place: "left", shown: false },
])
const USUAL = SET.usual
const holding = (value: unknown) => ({ getItem: () => (typeof value === "string" ? value : JSON.stringify(value)) })
const placeOf = (all: typeof USUAL, id: string) => all.panels.find((p) => p.id === id)!.place

test("a workspace is kept, and a broken one is put right", () => {
  let kept = ""
  const mine = change({ ...USUAL, on: true }, "spots", { place: "window", rolled: true, x: 7, screen: { x: -900, y: 5, w: 600, h: 400 } })
  SET.save({ setItem: (key, value) => { kept = `${key} ${value}` } }, mine)
  assert.ok(kept.startsWith("some.app {"))
  assert.deepEqual(SET.read(holding(kept.slice(9))), mine)
  assert.deepEqual(SET.read(holding("{")), USUAL)
  const odd = SET.read(holding({ on: 1, left: 900, panels: [{ id: "map", place: "roof", shown: true, w: 1, x: -50, screen: { x: 1 } }, { id: "map" }, { id: "gone" }, null] }))
  assert.deepEqual([odd.on, odd.left, odd.panels.length], [false, 45, 4])
  assert.deepEqual([odd.panels[0]!.place, odd.panels[0]!.w, odd.panels[0]!.x, odd.panels[0]!.screen], ["middle", 220, 0, null])
  // A panel that is new since then does not come up by itself.
  assert.deepEqual(odd.panels.filter((p) => p.shown).map((p) => p.id), ["map"])
})

test("a panel moves within its column and the keys follow", () => {
  assert.deepEqual(walk(USUAL), ["map", "log", "spots"])
  assert.deepEqual(walk(shift(USUAL, "log", -1)), ["log", "map", "spots"])
  assert.equal(shift(USUAL, "map", -1), USUAL)
  assert.equal(shift(USUAL, "text", 1), USUAL)
  assert.deepEqual(inPlace(change(USUAL, "log", { place: "bottom" }), "bottom").map((p) => p.id), ["log"])
})

test("a panel cannot be lost outside or made too small", () => {
  const at = moved(USUAL, "map", 5000, -20, { w: 1000, h: 600 }).panels.find((p) => p.id === "map")!
  assert.deepEqual([at.x, at.y], [920, 0])
  assert.equal(resize(USUAL, "right", 1).right, 12)
})

test("a pulled panel is dropped beside another one or at an empty edge", () => {
  const size = { w: 1000, h: 600 }
  const docked = [{ id: "map", x: 0, y: 0, w: 650, h: 300 }, { id: "log", x: 0, y: 300, w: 650, h: 300 }, { id: "spots", x: 650, y: 0, w: 350, h: 600 }] as const
  const pull = (id: "map" | "log" | "spots", x: number, y: number) => dropAt(USUAL, id, docked, x, y, size)
  // Above the log, which is where the spots then stand.
  const above = pull("spots", 400, 320)!
  assert.deepEqual([above.place, above.next, above.box], ["middle", { id: "log", after: false }, { x: 0, y: 300, w: 650, h: 150 }])
  assert.deepEqual(walk(drop(USUAL, "spots", above)), ["map", "spots", "log"])
  assert.deepEqual(walk(drop(USUAL, "map", pull("map", 400, 500)!)), ["log", "map", "spots"])
  // An empty edge takes it. The right one is taken, unless by the panel itself.
  assert.equal(placeOf(drop(USUAL, "log", pull("log", 20, 200)!), "log"), "left")
  assert.equal(pull("map", 500, 590)!.place, "bottom")
  assert.deepEqual(pull("map", 990, 100)!.next, { id: "spots", after: false })
  assert.equal(pull("spots", 990, 100)!.place, "right")
  // Its own box and the outside change nothing.
  assert.equal(pull("map", 300, 100), null)
  assert.equal(pull("map", -5, 100), null)
  // Side by side at the bottom.
  const low = change(USUAL, "spots", { place: "bottom" })
  const at = dropAt(low, "map", [{ id: "spots", x: 0, y: 420, w: 1000, h: 180 }], 700, 500, size)!
  assert.deepEqual([at.place, at.next, at.box.x], ["bottom", { id: "spots", after: true }, 500])
})
