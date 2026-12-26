import assert from "node:assert/strict"
import { test } from "node:test"

import { walk } from "@fathom/ui/panels"

import { moveButton, PANELS, readButtons, USUAL_BUTTONS } from "./workspace.ts"

const holding = (value: unknown) => ({ getItem: () => (typeof value === "string" ? value : JSON.stringify(value)) })

test("the panels come as before, and what was kept is read", () => {
  assert.deepEqual(walk(PANELS.usual), ["map", "log", "spots", "alerts"])
  const kept = PANELS.read(holding({ on: true, panels: [{ id: "decodes", place: "bottom", shown: true, rolled: false, x: 1, y: 2, w: 300, h: 200 }], left: 20, right: 30, bottom: 25 }))
  assert.deepEqual([kept.on, walk(kept), kept.left], [true, ["decodes"], 20])
})

test("buttons move and hide, and a new one is not lost", () => {
  assert.equal(moveButton(USUAL_BUTTONS, "map", -1), USUAL_BUTTONS)
  assert.deepEqual(moveButton(USUAL_BUTTONS, "map", 1).order.slice(0, 2), ["activity", "map"])
  const read = readButtons(holding({ order: ["qsl", "nope"], hidden: ["map", "help"] }))
  assert.deepEqual([read.order[0], read.order.length, read.hidden], ["qsl", USUAL_BUTTONS.order.length, ["map"]])
})
