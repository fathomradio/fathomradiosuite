import assert from "node:assert/strict"
import test from "node:test"
import { dismissOnBackdrop as events } from "./backdrop.ts"

test("only a primary click starting and ending outside closes the drawer", () => {
  let closes = 0
  const dialog = {
    getBoundingClientRect: () => ({ left: 100, right: 500, top: 0, bottom: 600 }),
    close: () => closes++,
  }
  const event = (x: number, button = 0) => ({ target: dialog, currentTarget: dialog, clientX: x, clientY: 120, button })
  for (const [start, end, button] of [[100,100,0],[101,99,0],[90,101,0],[90,90,2]]) {
    events.onPointerDownCapture(event(start, button))
    events.onClick(event(end))
  }
  events.onPointerDownCapture(event(90))
  events.onPointerCancel(event(90))
  events.onClick(event(90))
  assert.equal(closes, 0)
  events.onPointerDownCapture(event(90))
  events.onClick(event(99))
  events.onClick(event(90))
  assert.equal(closes, 1)
})
