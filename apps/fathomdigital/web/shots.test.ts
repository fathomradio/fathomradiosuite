import assert from "node:assert/strict"
import { test } from "node:test"
import type { Heard } from "./api.ts"
import { about, bandOf, isOpen, isWhole, KEEP, nextTo, shotName, takePicture, type Shot } from "./shots.ts"

const start = (picture: number, header = true): Heard => ({ type: "picture", picture, name: "Robot 36", width: 2, height: 2, header, off_hz: 0, started_ms: Date.UTC(2026, 11, 23, 20, 9, 15) })
const rows = (picture: number, first: number, ...rgb: number[]): Heard => ({ type: "picture_rows", picture, first, rgb: btoa(String.fromCharCode(...rgb)) })
const all = (...heard: Heard[]) => heard.reduce<Shot[]>((shots, h) => takePicture(shots, h, 14.23e6, false), [])

test("a picture is painted as its rows come, and once more at its end", () => {
  let [shot] = all(start(1), rows(1, 0, 1, 2, 3, 4, 5, 6))
  assert.deepEqual([...shot!.rgba], [1, 2, 3, 255, 4, 5, 6, 255, 0, 0, 0, 255, 0, 0, 0, 255])
  assert.equal(shot!.rows, 1)
  assert.equal(about(shot!), "Robot 36 · 2026-12-23 20:09 UTC · 20 m, 14.230 MHz · 50%")
  ;[shot] = takePicture([shot!], { type: "picture_done", picture: 1, rows: 2, clock_ppm: 0, off_hz: 5, rgb: btoa("\x09".repeat(12)) }, null, false)
  assert.ok(isWhole(shot!) && !isOpen(shot!) && shot!.rgba[12] === 9)
  assert.equal(shotName(shot!), "robot-36-20261223T200915Z.png")
})

test("a picture that ends early says so, and one that was none goes away", () => {
  const [late] = all(start(1, false), rows(1, 0, 1, 2, 3, 4, 5, 6), { type: "ended", why: null })
  assert.ok(!isOpen(late!) && about(late!).endsWith("1 of 2 rows, the top is missing"))
  assert.deepEqual(all(start(1), { type: "picture_dropped", picture: 1 }), [])
  // Names start over with the receiver.
  const again = all(start(1), { type: "ended", why: null }, start(1), rows(1, 0, 7, 7, 7, 7, 7, 7))
  assert.deepEqual(again.map((s) => [s.rows, s.key]), [[0, 1], [1, 2]])
})

test("only the newest are kept, and keys find their neighbors", () => {
  const many = all(...Array.from({ length: KEEP + 3 }, (_, n) => start(n)))
  assert.deepEqual([many.length, many[0]!.key], [KEEP, 4])
  assert.deepEqual([nextTo(many, 5, -1), nextTo(many, 4, -1), nextTo(many, 14, KEEP)], [4, 4, 15])
  assert.deepEqual([bandOf(7.171e6), bandOf(9e6)], ["40 m", null])
})
