import assert from "node:assert/strict"
import { test } from "node:test"
import type { Heard } from "./api.ts"
import { about, HELL, inked, SHADES, stripName, takeColumns, type Line } from "./strips.ts"

const LINE = HELL.hell!.line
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
  const rgba = inked({ key: 1, mode: "hell", atMs: 0, shades })
  const dark = Array.from({ length: LINE * 2 * SHADES }, (_, n) => n).filter((n) => rgba[4 * n] === 0)
  assert.deepEqual(dark, [(SHADES - 1) * LINE + 1, (2 * SHADES - 1) * LINE + 1])
  assert.equal(rgba[3], 255)
  assert.equal(stripName(Date.UTC(2026, 11, 23, 20, 9, 15)), "hell-20261223T200915Z.png")
})

test("another kind starts a line of its own, and tuning does not", () => {
  const signal = (mode: string, center_hz = 1000): Heard => ({ type: "signal", id: 0, mode, center_hz, width_hz: 200, snr_db: null, reversed: false })
  const lines = all({ type: "started" } as Heard, signal("hell-cmt"), columns(300, 1), signal("hell-cmt", 1010), columns(150, 1), signal("hell-smt"), signal("hell"), columns(5, 1))
  assert.deepEqual(lines.map((l) => [l.key, l.mode, l.shades.length / SHADES]), [[1, "hell-cmt", 400], [2, "hell-cmt", 50], [4, "hell", 5]])
  assert.match(about(lines[0]!), /^C\/MT-Hell letters/)
})

test("a column of the multi-tone kinds is drawn once", () => {
  const shades = new Uint8Array(SHADES)
  shades[0] = 255
  const rgba = inked({ key: 1, mode: "hell-smt", atMs: 0, shades })
  assert.equal(rgba.length, 640 * SHADES * 4)
  assert.deepEqual(Array.from({ length: 640 * SHADES }, (_, n) => n).filter((n) => rgba[4 * n] === 0), [(SHADES - 1) * 640])
})
