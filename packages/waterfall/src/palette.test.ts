import assert from "node:assert/strict"
import { test } from "node:test"

import { BUILT_IN_PALETTES, paletteRamp, paletteWords, parsePalettes } from "./palette.ts"

test("a ramp is 256 colors and the ends match the stops", () => {
  const ocean = BUILT_IN_PALETTES[0]!.colors
  const ramp = paletteRamp(ocean)
  assert.equal(ramp.length, 256 * 3)
  assert.deepEqual([ramp[0], ramp[1], ramp[2]], [0x04, 0x08, 0x0e])
  assert.deepEqual([ramp[255 * 3], ramp[255 * 3 + 1], ramp[255 * 3 + 2]], [0xff, 0xf6, 0xd6])
  const words = paletteWords(ocean)
  assert.equal(words.length, 256)
  assert.equal(words[0]! & 0xff, 0x04)
})

test("a list of hex stops is one palette", () => {
  const parsed = parsePalettes(JSON.stringify(["#000", "#fff"]), "Sample")
  assert.equal(parsed.palettes.length, 1)
  assert.deepEqual(parsed.palettes[0]!.colors, ["#000000", "#ffffff"])
  assert.equal(parsed.skipped, 0)
})
