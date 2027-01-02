import { test } from "node:test"
import assert from "node:assert/strict"
import { ColumnRing } from "./src/column-ring.ts"
import { DEFAULT_WATERFALL } from "./src/waterfall-view.ts"
import { foldSpectrum, displayOf } from "./src/live-spectrum.ts"
import type { Analysis } from "./src/types.ts"

test("pausing keeps the existing spectrum until a replacement arrives", () => {
  const ring = new ColumnRing()
  const view = { ...DEFAULT_WATERFALL, paused: true }
  const update = (current: Analysis | null, value: number, replace: boolean) =>
    foldSpectrum(ring, current, [value, value], 2, 10, 0, 8000, 7025, 80, [], [], view, replace, 1, false)
  const first = update(null, 10, false)
  assert.equal(first.spectrogram.columnCount, 1)
  update(first, 20, false)
  assert.deepEqual([...ring.snapshot()], [10, 10])
  update(first, 30, true)
  assert.deepEqual([...ring.snapshot()], [30, 30])
  assert.equal(displayOf(view).window, view.fftWindow)
})
