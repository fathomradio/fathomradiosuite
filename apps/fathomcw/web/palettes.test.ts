import assert from "node:assert/strict"
import test from "node:test"
import { BUILT_IN_PALETTES, findPalette, paletteRamp, paletteWords, parsePalettes, readUserPalettes, writeUserPalettes } from "./src/palettes.ts"

test("built-in palettes are plain hex lists, dark to bright", () => {
  for (const palette of BUILT_IN_PALETTES) {
    assert.ok(palette.colors.length >= 2, palette.id)
    assert.ok(palette.colors.every((color) => /^#[0-9a-f]{6}$/.test(color)), palette.id)
    const ramp = paletteRamp(palette.colors)
    const luma = (i: number) => ramp[i * 3] * 0.3 + ramp[i * 3 + 1] * 0.59 + ramp[i * 3 + 2] * 0.11
    assert.ok(luma(255) > luma(0) + 100, palette.id)
  }
  assert.ok(BUILT_IN_PALETTES.some((palette) => palette.id === "vivid"))
})

test("a dropped-in list of hex stops becomes a palette", () => {
  const { palettes, error } = parsePalettes('["#000", "#ff0000", "#FFFFFF"]', "Embers")
  assert.equal(error, undefined)
  assert.equal(palettes[0].name, "Embers")
  assert.deepEqual(palettes[0].colors, ["#000000", "#ff0000", "#ffffff"])
  const ramp = paletteRamp(palettes[0].colors)
  assert.deepEqual(Array.from(ramp.slice(0, 3)), [0, 0, 0])
  assert.deepEqual(Array.from(ramp.slice(255 * 3)), [255, 255, 255])
  // Halfway is the middle stop.
  assert.equal(ramp[128 * 3], 255)
})

test("named palettes and lists of them load; bad ones explain why", () => {
  const two = parsePalettes(JSON.stringify([{ name: "A", colors: ["#000000", "#00ff00"] }, { name: "B", colors: ["#111111", "#eeeeee"] }]))
  assert.deepEqual(two.palettes.map((palette) => palette.name), ["A", "B"])
  assert.match(parsePalettes("nope").error ?? "", /JSON/)
  assert.match(parsePalettes('["#000"]').error ?? "", /two colors/)
  assert.match(parsePalettes('["#000", "blue"]').error ?? "", /blue/)
})

test("user palettes round-trip and never replace a built-in", () => {
  const { palettes } = parsePalettes('{"name": "Mine", "colors": ["#000000", "#ffffff"]}')
  const saved = readUserPalettes(writeUserPalettes(palettes))
  assert.equal(saved[0].name, "Mine")
  assert.equal(findPalette(saved[0].id, saved).name, "Mine")
  assert.equal(findPalette("missing", saved).id, BUILT_IN_PALETTES[0].id)
  assert.equal(readUserPalettes("garbage").length, 0)
})

test("packed palette words are RGBA in memory order", () => {
  const words = paletteWords(["#102030", "#405060"])
  const bytes = new Uint8Array(words.buffer)
  assert.deepEqual(Array.from(bytes.slice(0, 4)), [0x10, 0x20, 0x30, 255])
})
