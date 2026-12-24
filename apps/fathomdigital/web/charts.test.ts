import assert from "node:assert/strict"
import { test } from "node:test"
import type { Heard } from "./api.ts"
import { about, AS_IT_CAME, chartName, fitted, isOpen, takeChart, toRgba, type Chart } from "./charts.ts"

const start = (chart: number, width = 4): Heard => ({ type: "chart", chart, ioc: 576, lpm: 120, width, phased: true, clock_ppm: 0, off_hz: 0, started_ms: Date.UTC(2026, 11, 23, 20, 9, 15) })
const rows = (chart: number, first: number, ...gray: number[]): Heard => ({ type: "chart_rows", chart, first, gray: btoa(String.fromCharCode(...gray)) })
const all = (...heard: Heard[]) => heard.reduce<Chart[]>((charts, h) => takeChart(charts, h, 8.0381e6, false), [])

test("a chart grows by rows, and ends without those of the stop tone", () => {
  let [chart] = all(start(1), rows(1, 0, 1, 2, 3, 4), rows(1, 1, 5, 6, 7, 8), rows(1, 2, 9, 9, 9, 9))
  assert.ok(isOpen(chart!) && about(chart!).endsWith("3 rows so far"))
  ;[chart] = takeChart([chart!], { type: "chart_done", chart: 1, rows: 2, end: "stop" }, null, false)
  assert.deepEqual([...chart!.gray], [1, 2, 3, 4, 5, 6, 7, 8])
  assert.equal(about(chart!), "2026-12-23 20:09 UTC · 8.0381 MHz · 120 lines a minute, IOC 576 · 2 rows")
  assert.equal(chartName(chart!), "wefax-20261223T200915Z-8038kHz.png")
  assert.deepEqual([...toRgba(chart!.gray).subarray(4, 8)], [2, 2, 2, 255])
})

test("more rows than there was room for are all there", () => {
  const many = Array.from({ length: 900 }, (_, n) => rows(1, n, n % 251, 0, 0, 0))
  const [chart] = all(start(1), ...many, { type: "ended", why: null })
  assert.deepEqual([chart!.rows, chart!.gray.length, chart!.gray[4 * 899], chart!.whole], [900, 3600, 899 % 251, false])
})

test("a chart without rows is none, and a new one ends the old", () => {
  assert.deepEqual(all(start(1), { type: "chart_done", chart: 1, rows: 0, end: "asked" }), [])
  assert.deepEqual(all(start(1), rows(1, 0, 1, 1, 1, 1), start(2)).map((c) => [c.key, isOpen(c)]), [[1, false], [2, true]])
})

test("the left edge, a slant and empty edges", () => {
  const [chart] = all(start(1), rows(1, 0, 1, 2, 3, 4), rows(1, 1, 1, 2, 3, 4), rows(1, 2, 1, 2, 3, 4))
  assert.deepEqual([...fitted(chart!, { ...AS_IT_CAME, shift: 1 }).gray.subarray(0, 4)], [2, 3, 4, 1])
  assert.deepEqual([...fitted(chart!, { ...AS_IT_CAME, slant: 2 }).gray], [1, 2, 3, 4, 2, 3, 4, 1, 3, 4, 1, 2])
  assert.deepEqual([...fitted(chart!, { ...AS_IT_CAME, slant: -2 }).gray.subarray(8)], [3, 4, 1, 2])
  // 16 by 16 with a mark of 8 by 8 in its middle.
  const wide = Array.from({ length: 16 }, (_, y) => rows(1, y, ...Array.from({ length: 16 }, (_, x) => (y >= 4 && y < 12 && x >= 4 && x < 12 && (x + y) % 2 ? 0 : 255))))
  const cut = fitted(all(start(1, 16), ...wide)[0]!, { ...AS_IT_CAME, crop: true })
  assert.deepEqual([cut.width, cut.height, cut.gray.length], [8, 8, 64])
})

test("empty edges of a new chart are cut off when that is chosen, and its rows are kept", () => {
  const came = all(start(1), rows(1, 0, 1, 2, 3, 4))
  const over = (crop: boolean) => takeChart(came, { type: "chart_done", chart: 1, rows: 1, end: "stop" }, null, false, crop)[0]!
  assert.deepEqual([over(true).fit.crop, over(false).fit.crop, [...over(true).gray]], [true, false, [1, 2, 3, 4]])
})
