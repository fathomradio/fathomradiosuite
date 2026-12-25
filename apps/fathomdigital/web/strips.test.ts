import assert from "node:assert/strict"
import { test } from "node:test"
import type { Heard } from "./api.ts"
import { inked, LINE, SHADES, stripName, takeColumns, type Line } from "./strips.ts"

const columns = (count: number, shade: number, at_ms = 1000): Heard => ({ type: "columns", shades: btoa(String.fromCharCode(...Array<number>(count * SHADES).fill(shade))), at_ms })
const all = (...heard: Heard[]) => heard.reduce<Line[]>(takeColumns, [])

test("columns fill one line after another", () => {
  const lines = all(columns(100, 1), columns(30, 2, 2000), columns(2 * LINE, 3, 3000))
  assert.deepEqual(lines.map((l) => [l.key, l.atMs, l.shades.length / SHADES]), [[1, 1000, LINE], [2, 2000, LINE], [3, 3000, LINE], [4, 3000, 11]])
  assert.deepEqual([lines[0]!.shades[100 * SHADES - 1], lines[0]!.shades[100 * SHADES]], [1, 2])
})

test("a pause starts a new line, and only one", () => {
  const ended: Heard = { type: "ended", why: null }
  assert.deepEqual(all(ended), [])
  const lines = all(columns(3, 1), ended, ended, columns(2, 1, 9000))
  assert.deepEqual(lines.map((l) => [l.atMs, l.shades.length / SHADES]), [[1000, 3], [9000, 2]])
})

test("the oldest lines go first", () => {
  const lines = all(...Array.from({ length: 410 }, () => columns(LINE, 0)))
  assert.deepEqual([lines.length, lines[0]!.key], [400, 11])
})

test("a column is drawn twice, with its first shade at the bottom", () => {
  const shades = new Uint8Array(2 * SHADES)
  shades[SHADES] = 255
  const rgba = inked({ key: 1, atMs: 0, shades })
  const dark = Array.from({ length: LINE * 2 * SHADES }, (_, n) => n).filter((n) => rgba[4 * n] === 0)
  assert.deepEqual(dark, [(SHADES - 1) * LINE + 1, (2 * SHADES - 1) * LINE + 1])
  assert.equal(rgba[3], 255)
  assert.equal(stripName(Date.UTC(2026, 11, 23, 20, 9, 15)), "hell-20261223T200915Z.png")
})
