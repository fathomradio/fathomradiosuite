import assert from "node:assert/strict"
import { test } from "node:test"

import {
  BUILT_IN_PALETTES,
  findPalette,
  mergePalettes,
  paletteRamp,
  paletteWords,
  parsePalettes,
  readUserPalettes,
  writeUserPalettes,
} from "./palette.ts"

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

test("one bad saved palette leaves the others alone", () => {
  const saved = JSON.stringify([
    { name: "Good", colors: ["#000000", "#ffffff"] },
    { name: "Broken", colors: ["#000000"] },
    { name: "Also good", colors: ["#101010", "#f0f0f0"] },
  ])
  const read = parsePalettes(saved)
  assert.deepEqual(read.palettes.map((palette) => palette.name), ["Good", "Also good"])
  assert.equal(read.skipped, 1)
  assert.match(read.error ?? "", /Palette 2 left out/)
  assert.deepEqual(readUserPalettes(saved).map((palette) => palette.name), ["Good", "Also good"])
})

test("names that spell the same get ids of their own", () => {
  const { palettes } = parsePalettes(JSON.stringify([
    { name: "My Pal", colors: ["#000000", "#ffffff"] },
    { name: "my-pal", colors: ["#000000", "#ff0000"] },
    { name: "Ночь", colors: ["#000000", "#00ff00"] },
    { name: "День", colors: ["#000000", "#0000ff"] },
  ]))
  const ids = palettes.map((palette) => palette.id)
  assert.equal(new Set(ids).size, 4)
  assert.deepEqual(ids, ["user-my-pal", "user-my-pal-2", "user-palette", "user-palette-2"])
  // Saved ids survive a round trip, so the chosen palette stays chosen.
  const again = readUserPalettes(writeUserPalettes(palettes))
  assert.deepEqual(again.map((palette) => palette.id), ids)
})

test("loading a palette again replaces it; a new name never takes another's id", () => {
  const first = parsePalettes('{"name": "Embers", "colors": ["#000000", "#ff0000"]}').palettes
  const { palettes: one } = mergePalettes([], first)
  const edited = parsePalettes('{"name": "Embers", "colors": ["#000000", "#ffff00"]}').palettes
  const replaced = mergePalettes(one, edited)
  assert.equal(replaced.palettes.length, 1)
  assert.deepEqual(replaced.palettes[0].colors, ["#000000", "#ffff00"])
  assert.equal(replaced.ids[0], one[0].id)
  const lookalike = parsePalettes('{"name": "embers!", "colors": ["#000000", "#00ffff"]}').palettes
  const both = mergePalettes(replaced.palettes, lookalike)
  assert.equal(both.palettes.length, 2)
  assert.notEqual(both.ids[0], one[0].id)
})
