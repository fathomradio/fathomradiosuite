import { test } from "node:test"
import assert from "node:assert/strict"
import { Coalescer, clickAction, movedTooFar } from "./src/click-guard.ts"
import { describeSource, statusLine } from "./src/status-line.ts"

test("a double-click tunes once", () => {
  // The browser sends click (detail 1), click (detail 2), then dblclick.
  const tune = [clickAction("tune", 1, false), clickAction("tune", 2, false), clickAction("tune", 0, true)]
  assert.deepEqual(tune, ["tune", "none", "none"])
  const follow = [clickAction("follow", 1, false), clickAction("follow", 2, false), clickAction("follow", 0, true)]
  assert.deepEqual(follow, ["follow", "none", "tune"])
  // A triple-click adds nothing.
  assert.equal(clickAction("tune", 3, false), "none")
  // Keyboard activation reports detail 0 and still counts.
  assert.equal(clickAction("tune", 0, false), "tune")
})

test("a drag is not a click", () => {
  assert.equal(movedTooFar(null, 10, 10), false)
  assert.equal(movedTooFar({ x: 100, y: 100 }, 103, 102), false)
  assert.equal(movedTooFar({ x: 100, y: 100 }, 140, 100), true)
})

test("identical requests close together are sent once", async () => {
  let now = 0
  let sent = 0
  const gate = new Coalescer<number>(250, () => now)
  const send = () => Promise.resolve(++sent)
  const a = gate.run("14025000", send)
  now = 100
  const b = gate.run("14025000", send)
  assert.equal(a, b)
  now = 120
  await gate.run("7025000", send)
  now = 140
  await gate.run("14025000", send)
  now = 500
  await gate.run("14025000", send)
  assert.equal(sent, 4, "a different target in between, or a later repeat, is sent again")
})

test("the status line keeps messages over the receiver summary", () => {
  const summary = "Live · audio from stdin, 8 kHz · 6 signals"
  assert.equal(statusLine("Tuned the radio.", true, summary), "Tuned the radio.")
  assert.equal(statusLine("Tuned the radio.", false, summary), summary)
  assert.equal(statusLine("Drop a recording to copy it offline.", false, ""), "Drop a recording to copy it offline.")
  assert.equal(describeSource("stdin pcm", 8000), "audio from stdin, 8 kHz")
  assert.equal(describeSource("audio input", 44100), "audio from the sound card, 44.1 kHz")
  assert.equal(describeSource("rtl_tcp"), "RTL-SDR over rtl_tcp")
})
