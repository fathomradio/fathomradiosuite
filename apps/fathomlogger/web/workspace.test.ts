import assert from "node:assert/strict"
import { test } from "node:test"

import { change, inPlace, moveButton, moved, PANELS, readButtons, readWorkspace, resize, saveWorkspace, shift, USUAL, USUAL_BUTTONS, walk } from "./workspace.ts"

const holding = (value: unknown) => ({ getItem: () => (typeof value === "string" ? value : JSON.stringify(value)) })

test("a workspace is kept, and a broken one is put right", () => {
  let kept = ""
  const mine = change({ ...USUAL, on: true }, "alerts", { place: "float", rolled: true, x: 7 })
  saveWorkspace({ setItem: (_, value) => { kept = value } }, mine)
  assert.deepEqual(readWorkspace(holding(kept)), mine)
  assert.deepEqual(readWorkspace(holding("{")), USUAL)
  const odd = readWorkspace(holding({ on: 1, left: 900, panels: [{ id: "map", place: "roof", shown: true, w: 1, x: -50 }, { id: "map" }, { id: "gone" }, null] }))
  assert.equal(odd.on, false)
  assert.equal(odd.left, 45)
  assert.equal(odd.panels.length, PANELS.length)
  assert.deepEqual([odd.panels[0]!.place, odd.panels[0]!.w, odd.panels[0]!.x], ["middle", 220, 0])
  // A panel that is new since then does not come up by itself.
  assert.deepEqual(odd.panels.filter((p) => p.shown).map((p) => p.id), ["map"])
})

test("a panel moves within its column and the keys follow", () => {
  assert.deepEqual(walk(USUAL), ["map", "log", "spots", "alerts"])
  assert.deepEqual(walk(shift(USUAL, "log", -1)), ["log", "map", "spots", "alerts"])
  assert.equal(shift(USUAL, "map", -1), USUAL)
  assert.equal(shift(USUAL, "bands", 1), USUAL)
  assert.deepEqual(inPlace(change(USUAL, "log", { place: "bottom" }), "bottom").map((p) => p.id), ["log"])
})

test("a panel cannot be lost outside or made too small", () => {
  const at = moved(USUAL, "map", 5000, -20, { w: 1000, h: 600 }).panels.find((p) => p.id === "map")!
  assert.deepEqual([at.x, at.y], [920, 0])
  assert.equal(resize(USUAL, "right", 1).right, 12)
})

test("buttons move and hide, and a new one is not lost", () => {
  assert.equal(moveButton(USUAL_BUTTONS, "map", -1), USUAL_BUTTONS)
  assert.deepEqual(moveButton(USUAL_BUTTONS, "map", 1).order.slice(0, 2), ["activity", "map"])
  const read = readButtons(holding({ order: ["qsl", "nope"], hidden: ["map", "help"] }))
  assert.deepEqual([read.order[0], read.order.length, read.hidden], ["qsl", USUAL_BUTTONS.order.length, ["map"]])
})
