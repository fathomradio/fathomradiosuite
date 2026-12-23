import assert from "node:assert/strict"
import { test } from "node:test"

import { parseDisplay } from "./display.ts"
import { overlay } from "./overlays.ts"
import { bandOf, DEFAULT_PINS, modeKind, pinColor } from "./pins.ts"

const seen = { sourceId: "1", observedAt: 0, layer: "spots", label: "K1ABC" }

test("a frequency has a band only inside its edges", () => {
  assert.equal(bandOf(14_074_000), "20m")
  assert.equal(bandOf(14_350_000), "20m")
  assert.equal(bandOf(14_350_001), undefined)
  assert.equal(bandOf(146_520_000), "2m")
  assert.equal(bandOf(undefined), undefined)
})

test("modes are CW, phone or digital, and an unnamed one is neither", () => {
  assert.deepEqual(["CW", "cwr", "USB", " fm ", "FT8", "RTTY", "PKTUSB", "", undefined].map(modeKind), ["cw", "cw", "phone", "phone", "digital", "digital", "digital", undefined, undefined])
})

test("a pin is colored by overlay, band or mode, and an app's own style wins", () => {
  assert.equal(pinColor(seen), overlay("spots")!.color)
  assert.equal(pinColor(seen, { ...DEFAULT_PINS, layers: { spots: "#123456" } }), "#123456")
  const band = { ...DEFAULT_PINS, color: "band" as const }
  assert.equal(pinColor({ ...seen, frequencyHz: 7_030_000 }, band), DEFAULT_PINS.bands["40m"])
  assert.equal(pinColor({ ...seen, band: "2M" }, band), DEFAULT_PINS.bands["2m"], "a contact without a frequency")
  assert.equal(pinColor({ ...seen, band: "9m" }, band), "var(--color-muted)")
  assert.equal(pinColor(seen, band), "var(--color-muted)", "unknown is not a band")
  const mode = { ...DEFAULT_PINS, color: "mode" as const }
  assert.equal(pinColor({ ...seen, mode: "CW" }, mode), DEFAULT_PINS.modes.cw)
  assert.equal(pinColor({ ...seen, style: { color: "red" } }, mode), "red")
})

test("stored pin settings are read back, and nonsense is the usual", () => {
  const kept = parseDisplay(JSON.stringify({ pins: { color: "band", squares: true, bands: { "20m": "#010203", "9m": "#010203" }, modes: { cw: "red" }, layers: { spots: "#040506", bad: "url(x)" } }, lines: { path: { width: 3 } } }))
  assert.equal(kept.pins.color, "band")
  assert.equal(kept.pins.squares, true)
  assert.equal(kept.pins.bands["20m"], "#010203")
  assert.equal("9m" in kept.pins.bands, false)
  assert.equal(kept.pins.modes.cw, DEFAULT_PINS.modes.cw)
  assert.deepEqual(kept.pins.layers, { spots: "#040506" })
  assert.equal(kept.lines.path.width, 3)
  assert.deepEqual(parseDisplay("[").pins, DEFAULT_PINS)
})
