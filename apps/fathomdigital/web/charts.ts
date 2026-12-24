// Weather charts: the one that is coming in, and the newest ones kept.

import type { Heard } from "./api.ts"
import { sender } from "./faxplan.ts"
import { utcMinute } from "./shots.ts"
import { readAll, saveAll } from "./store.ts"

/** How a chart is put straight. The chart that came is never changed. */
export interface Fit {
  /** Where the left edge is, in points. */
  shift: number
  /** How far the last row is moved to the left against the first, in points. */
  slant: number
  /** Cut off the empty edges. */
  crop: boolean
}
export const AS_IT_CAME: Fit = { shift: 0, slant: 0, crop: false }
export const isAsItCame = (f: Fit) => !f.shift && !f.slant && !f.crop

export interface Chart {
  key: number
  /** The receiver's name for it while it is coming in. */
  chart: number | null
  ioc: number
  lpm: number
  width: number
  /** From black to white, a byte a point. It has room for more rows than came. */
  gray: Uint8Array<ArrayBuffer>
  rows: number
  /** Its left edge is known. */
  phased: boolean
  /** Its stop tone came. */
  whole: boolean
  offHz: number
  atMs: number
  /** Where the radio was tuned, when that is known. */
  dialHz: number | null
  test: boolean
  fit: Fit
}

export const KEEP = 12
export const isOpen = (c: Chart) => c.chart !== null

const ended = (c: Chart, rows = c.rows, whole = false): Chart => (isOpen(c) ? { ...c, chart: null, rows, whole, gray: c.gray.slice(0, rows * c.width) } : c)

/** What becomes of the charts, oldest first. Anything else changes nothing. With `crop` each one that is over is shown without its empty edges. */
export function takeChart(charts: Chart[], heard: Heard, dialHz: number | null, test: boolean, crop = false): Chart[] {
  if (heard.type === "started" || heard.type === "away" || heard.type === "ended") return charts.map((c) => ended(c))
  if (heard.type === "chart") {
    const key = Math.max(0, ...charts.map((c) => c.key)) + 1
    const chart: Chart = {
      key, chart: heard.chart, ioc: heard.ioc, lpm: heard.lpm, width: heard.width, gray: new Uint8Array(heard.width * 400), rows: 0,
      phased: heard.phased, whole: false, offHz: heard.off_hz, atMs: heard.started_ms, dialHz, test, fit: AS_IT_CAME,
    }
    return [...charts.map((c) => ended(c)), chart].slice(-KEEP)
  }
  if (heard.type === "chart_done") return charts.map((c) => (c.chart === heard.chart ? { ...ended(c, heard.rows, heard.end === "stop"), fit: crop ? { ...c.fit, crop } : c.fit } : c)).filter((c) => isOpen(c) || c.rows > 0)
  if (heard.type !== "chart_rows") return charts
  return charts.map((c) => {
    if (c.chart !== heard.chart) return c
    const more = Uint8Array.from(atob(heard.gray), (l) => l.charCodeAt(0))
    const at = heard.first * c.width
    let gray = c.gray
    if (at + more.length > gray.length) {
      gray = new Uint8Array(2 * (at + more.length))
      gray.set(c.gray)
    }
    // The same memory: it is large, and only added to.
    gray.set(more, at)
    return { ...c, gray, rows: (at + more.length) / c.width }
  })
}

export interface Image {
  width: number
  height: number
  gray: Uint8Array<ArrayBuffer>
}

/** Rows and columns of an edge that say nothing: all of them are nearly white, or nearly black. */
function edges(count: number, empty: (n: number) => boolean): [number, number] {
  // No more than a quarter from each side, so a pale chart is not lost.
  const most = Math.floor(count / 4)
  let from = 0
  let to = count
  while (from < most && empty(from)) from++
  while (count - to < most && empty(to - 1)) to--
  return [from, to]
}

/** The chart as it is shown, saved and printed. */
export function fitted(c: Chart, fit: Fit = c.fit): Image {
  const { width, rows } = c
  let gray = c.gray.subarray(0, width * rows) as Uint8Array<ArrayBuffer>
  if (fit.shift || fit.slant) {
    const out = new Uint8Array(width * rows)
    for (let y = 0; y < rows; y++) {
      const move = fit.shift + (rows > 1 ? Math.round((fit.slant * y) / (rows - 1)) : 0)
      const by = ((move % width) + width) % width
      const row = gray.subarray(y * width, (y + 1) * width)
      out.set(row.subarray(by), y * width)
      out.set(row.subarray(0, by), y * width + width - by)
    }
    gray = out
  }
  if (!fit.crop || rows < 8) return { width, height: rows, gray }
  const judge = (count: number, value: (n: number) => number) => {
    let [dark, light] = [0, 0]
    for (let n = 0; n < count; n++) {
      const v = value(n)
      if (v > 200) light++
      else if (v < 55) dark++
    }
    return Math.max(dark, light) >= 0.98 * count
  }
  const [top, bottom] = edges(rows, (y) => judge(width, (x) => gray[y * width + x]!))
  const [left, right] = edges(width, (x) => judge(bottom - top, (y) => gray[(top + y) * width + x]!))
  const out = new Uint8Array((right - left) * (bottom - top))
  for (let y = top; y < bottom; y++) out.set(gray.subarray(y * width + left, y * width + right), (y - top) * (right - left))
  return { width: right - left, height: bottom - top, gray: out }
}

/** Gray as a canvas takes it. */
export function toRgba(gray: Uint8Array): Uint8ClampedArray<ArrayBuffer> {
  const out = new Uint8ClampedArray(gray.length * 4)
  for (let n = 0; n < gray.length; n++) {
    out[4 * n] = out[4 * n + 1] = out[4 * n + 2] = gray[n]!
    out[4 * n + 3] = 255
  }
  return out
}

/** Everything known about a chart, in one line. */
export function about(c: Chart): string {
  const from = c.dialHz === null ? undefined : sender(c.dialHz, c.atMs)
  const place = c.dialHz === null ? [] : [`${(c.dialHz / 1e6).toFixed(4)} MHz`]
  const state = isOpen(c) ? `${c.rows} rows so far` : `${c.rows} rows${c.whole ? "" : ", no stop tone"}`
  return [...(c.test ? ["Test"] : []), `${utcMinute(c.atMs)} UTC`, ...place, ...(from ? [from] : []), `${c.lpm} lines a minute, IOC ${c.ioc}`, state].join(" · ")
}

/** `wefax-20261223T200915Z-8040kHz.png` */
export const chartName = (c: Chart) => `wefax-${new Date(c.atMs).toISOString().replace(/[-:]|\.\d+/g, "")}${c.dialHz === null ? "" : `-${Math.round(c.dialHz / 1000)}kHz`}.png`

const DB = "fathom.digital.charts"
export const readCharts = async () => (await readAll<Chart>(DB)).filter((c) => c.gray?.length === c.width * c.rows && c.fit).slice(-KEEP)
export const saveCharts = (charts: Chart[]) => saveAll(DB, charts.filter((c) => !isOpen(c) && !c.test))
