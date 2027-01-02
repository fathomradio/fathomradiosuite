import assert from "node:assert/strict"
import { test } from "node:test"
import { isPlain, PLAIN, retouch, touched, type Touch } from "./retouch.ts"

const gray = (...values: number[]) => new Uint8ClampedArray(values.flatMap((v) => [v, v, v, 255]))
const seen = (p: Uint8ClampedArray) => [...p].filter((_, n) => n % 4 === 0)

test("without a change it is the same picture, and never written to", () => {
  const p = gray(10, 20, 30, 40)
  assert.equal(retouch(p, 2, 2, 2, PLAIN), p)
  assert.ok(isPlain({ ...PLAIN }))
  retouch(p, 2, 2, 2, { ...PLAIN, invert: true, sharp: 2, noise: true })
  assert.deepEqual(seen(p), [10, 20, 30, 40])
})

test("light, contrast and inversion", () => {
  const p = gray(0, 100, 150, 255)
  assert.deepEqual(seen(retouch(p, 4, 1, 1, { ...PLAIN, invert: true })), [255, 155, 105, 0])
  const [, a, b] = seen(retouch(p, 4, 1, 1, { ...PLAIN, contrast: 50 }))
  assert.ok(a! < 100 && b! > 150)
  assert.ok(seen(retouch(p, 4, 1, 1, { ...PLAIN, light: 50 }))[1]! > 150)
  const opacity = retouch(p, 4, 1, 1, { ...PLAIN, invert: true })
  assert.ok([3, 7, 11, 15].every((n) => opacity[n] === 255))
})

test("automatic contrast goes by the rows that came", () => {
  // The last row is black because nothing came.
  const p = gray(100, 120, 140, 0, 0, 0)
  assert.deepEqual(seen(retouch(p, 3, 2, 1, { ...PLAIN, auto: true })).slice(0, 3), [0, 128, 255])
  assert.deepEqual(seen(retouch(p, 3, 2, 1, { ...PLAIN, equal: true })).slice(0, 3), [85, 170, 255])
})

test("a speck goes, an edge is softened or sharpened", () => {
  const speck = gray(50, 50, 50, 50, 255, 50, 50, 50, 50)
  assert.deepEqual(new Set(seen(retouch(speck, 3, 3, 3, { ...PLAIN, noise: true }))), new Set([50]))
  const edge = gray(50, 50, 200, 200)
  const soft = seen(retouch(edge, 4, 1, 1, { ...PLAIN, sharp: -2 }))
  const hard = seen(retouch(edge, 4, 1, 1, { ...PLAIN, sharp: 1 }))
  assert.ok(soft[1]! > 50 && soft[2]! < 200 && hard[1]! < 50 && hard[2]! > 200)
})

test("each change is one step back, however far a slider moved", () => {
  let steps: Touch[] = [PLAIN]
  for (const part of [{ light: 1 }, { light: 9 }, { light: 20 }, { invert: true }, { light: 25 }, { light: 30 }, PLAIN]) steps = touched(steps, part)
  assert.deepEqual(steps.map((s) => [s.light, s.invert]), [[0, false], [20, false], [20, true], [30, true], [0, false]])
  for (let n = 0; n < 200; n++) steps = touched(steps, { invert: n % 2 === 0 })
  assert.equal(steps.length, 50)
})
