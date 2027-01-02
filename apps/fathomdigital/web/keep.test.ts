import assert from "node:assert/strict"
import { test } from "node:test"
import type { Chart } from "./charts.ts"
import { justOver, toBase64, type Coming } from "./keep.ts"
import type { Shot } from "./shots.ts"

const shot = (key: number, picture: number | null, more: Partial<Shot> = {}) => ({ key, picture, rows: 10, test: false, ...more }) as Shot
const chart = (key: number, chart: number | null) => ({ key, chart, rows: 10, test: false }) as Chart

test("each picture and chart is taken once, when it is over", () => {
  let coming: Coming = { shots: [], charts: [] }
  const step = (shots: Shot[], charts: Chart[]) => {
    const over = justOver(coming, shots, charts)
    coming = over.coming
    return [over.shots.map((s) => s.key), over.charts.map((c) => c.key)]
  }
  // Read back from the last time.
  assert.deepEqual(step([shot(1, null)], [chart(1, null)]), [[], []])
  assert.deepEqual(step([shot(1, null), shot(2, 7), shot(3, 8, { test: true })], [chart(2, 4)]), [[], []])
  assert.deepEqual(step([shot(1, null), shot(2, null), shot(3, null, { test: true })], [chart(2, 4)]), [[2], []])
  assert.deepEqual(step([shot(1, null), shot(2, null)], [chart(2, null)]), [[], [2]])
  assert.deepEqual(step([shot(2, null)], [chart(2, null)]), [[], []])
})

test("a file is given in base64", async () => {
  const bytes = Uint8Array.from({ length: 20_000 }, (_, n) => n % 251)
  assert.equal(await toBase64(new Blob([bytes])), Buffer.from(bytes).toString("base64"))
})
