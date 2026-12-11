// Waterfall and spectrum painter.
//
// The waterfall keeps its own image, one line per spectrum row, as wide as
// the canvas is in device pixels. Each frame only the new rows are colored
// and uploaded; the rest of the image is reused and drawn in two pieces, so
// the cost of a frame does not grow with the history or the screen size.
// Everything is repainted only when the view, the palette or the history
// itself changes (a zoom, a retune, a new recording).

import type { Analysis, Channel, Spectrogram } from "./types"
import { LEGACY_RANGE, type ColumnRing } from "./column-ring"
import { dbWindow, niceTicks, visibleBins, type WaterfallView, DEFAULT_WATERFALL } from "./waterfall-view"

const MAX_PAINT_COLUMNS = 1200

/** Rows as the painter reads them, from the live ring or a whole recording. */
type Source = {
  bins: number
  count: number
  row(t: number): Uint8Array
  range(t: number): [number, number]
  /** Rows added so far; the painter colors only the ones it has not seen. */
  written: number
  /** Changes when stored rows change other than by adding new ones. */
  epoch: string
  live: boolean
}

let sourceIds = 0
const staticSources = new WeakMap<Spectrogram, Source>()

function fitSpectrogram(spec: Spectrogram): { columns: Uint8Array; count: number } {
  const bins = spec.bins
  if (spec.columnCount <= MAX_PAINT_COLUMNS || bins === 0) {
    const columns = spec.columns instanceof Uint8Array ? spec.columns : Uint8Array.from(spec.columns)
    return { columns, count: spec.columnCount }
  }
  const group = Math.ceil(spec.columnCount / MAX_PAINT_COLUMNS)
  const cols = Math.ceil(spec.columnCount / group)
  const columns = new Uint8Array(cols * bins)
  for (let column = 0; column < cols; column += 1) {
    const start = column * group
    const end = Math.min(spec.columnCount, start + group)
    for (let bin = 0; bin < bins; bin += 1) {
      let peak = 0
      for (let frame = start; frame < end; frame += 1) peak = Math.max(peak, spec.columns[frame * bins + bin] ?? 0)
      columns[column * bins + bin] = peak
    }
  }
  return { columns, count: cols }
}

function ringSource(ring: ColumnRing): Source {
  return {
    bins: ring.bins,
    count: ring.length,
    row: (t) => ring.row(t),
    range: (t) => ring.range(t),
    written: ring.written,
    epoch: `ring|${ring.epoch}`,
    live: true,
  }
}

function sourceOf(spec: Spectrogram): Source | null {
  if (spec.ring) return spec.ring.bins === spec.bins && spec.ring.length > 0 ? ringSource(spec.ring) : null
  const cached = staticSources.get(spec)
  if (cached) return cached
  if (!spec.bins || !spec.columnCount || spec.columns.length < spec.bins * spec.columnCount) return null
  const { columns, count } = fitSpectrogram(spec)
  const bins = spec.bins
  const range: [number, number] =
    typeof spec.dbMin === "number" && typeof spec.dbMax === "number" && spec.dbMax > spec.dbMin ? [spec.dbMin, spec.dbMax] : LEGACY_RANGE
  sourceIds += 1
  const source: Source = {
    bins,
    count,
    row: (t) => columns.subarray(t * bins, (t + 1) * bins),
    range: () => range,
    written: count,
    epoch: `static|${sourceIds}`,
    live: false,
  }
  staticSources.set(spec, source)
  return source
}

type Painter = {
  key: string
  epoch: string
  painted: number
  width: number
  rows: number
  off: HTMLCanvasElement
  octx: CanvasRenderingContext2D
  line: ImageData
  words: Uint32Array
  /** Newest line's row in `off` (live). */
  head: number
  map0: Int32Array
  map1: Int32Array
  noiseDb: number | null
  avg: Float32Array | null
  peak: Float32Array | null
  lastPaint: number
  lutKey: string
  lut: Uint32Array
}

const painters = new WeakMap<HTMLCanvasElement, Painter>()

/** The noise level the auto range follows, in dBFS, once something is painted. */
export function noiseLevel(canvas: HTMLCanvasElement | null): number | null {
  return (canvas && painters.get(canvas)?.noiseDb) ?? null
}

/** Median of a row's visible bins, as dBFS: the noise, on a band that is mostly empty. */
function rowNoise(row: Uint8Array, bin0: number, bin1: number, range: [number, number], counts: Uint32Array) {
  counts.fill(0)
  for (let b = bin0; b < bin1; b += 1) counts[row[b]] += 1
  const want = Math.max(1, Math.floor((bin1 - bin0) * 0.5))
  let seen = 0
  let v = 0
  for (; v < 256; v += 1) {
    seen += counts[v]
    if (seen >= want) break
  }
  return range[0] + (v / 255) * (range[1] - range[0])
}

function buildLut(lut: Uint32Array, words: Uint32Array, range: [number, number], lo: number, hi: number) {
  const span = Math.max(1, hi - lo)
  const step = (range[1] - range[0]) / 255
  for (let v = 0; v < 256; v += 1) {
    const t = (range[0] + v * step - lo) / span
    lut[v] = words[Math.max(0, Math.min(255, Math.round(t * 255)))]
  }
}

export type PaintOptions = {
  view?: WaterfallView
  /** Live: newest row at the top, so the waterfall runs downward. A recording keeps time running down the page. */
  newestOnTop?: boolean
  /** Packed palette colors, weakest first (see paletteWords). */
  palette: Uint32Array
  paletteId: string
}

export function paintPassband(
  canvas: HTMLCanvasElement,
  spectrum: HTMLCanvasElement | null,
  analysis: Analysis,
  channels: Channel[],
  options: PaintOptions,
) {
  const view = options.view ?? DEFAULT_WATERFALL
  const spec = analysis.spectrogram
  const source = sourceOf(spec)
  if (!source) return
  const bins = source.bins
  const band = visibleBins(spec.freqMinHz, spec.binHz, bins, view)
  const span = band.bin1 - band.bin0
  const dpr = window.devicePixelRatio || 1
  const width = Math.max(1, Math.floor(canvas.clientWidth * dpr))
  const height = Math.max(1, Math.floor(canvas.clientHeight * dpr))
  if (canvas.width !== width) canvas.width = width
  if (canvas.height !== height) canvas.height = height
  const ctx = canvas.getContext("2d")
  if (!ctx) return

  const rows = source.live ? Math.max(1, spec.ring?.capacity ?? source.count) : source.count
  const manual = view.autoRange ? `auto|${view.wfAutoMinDb}|${view.wfAutoMaxDb}` : `fixed|${view.wfMinDb}|${view.wfMaxDb}`
  const key = `${width}|${rows}|${bins}|${band.bin0}|${span}|${options.paletteId}|${manual}|${source.live}`
  let p = painters.get(canvas)
  const fresh = !p || p.key !== key || p.epoch !== source.epoch || source.written < p.painted
  if (!p || p.width !== width || p.rows !== rows) {
    const off = p?.off ?? document.createElement("canvas")
    off.width = width
    off.height = rows
    const octx = off.getContext("2d")
    if (!octx) return
    p = {
      key: "",
      epoch: "",
      painted: 0,
      width,
      rows,
      off,
      octx,
      line: octx.createImageData(width, 1),
      words: new Uint32Array(0),
      head: 0,
      map0: new Int32Array(width),
      map1: new Int32Array(width),
      noiseDb: p?.noiseDb ?? null,
      avg: null,
      peak: null,
      lastPaint: 0,
      lutKey: "",
      lut: new Uint32Array(256),
    }
    p.words = new Uint32Array(p.line.data.buffer)
    painters.set(canvas, p)
  }
  const state = p
  if (fresh) {
    // Which bins land on each pixel: the loudest of several when zoomed out,
    // the nearest when zoomed in.
    for (let x = 0; x < width; x += 1) {
      const a = band.bin0 + Math.floor((x * span) / width)
      const b = band.bin0 + Math.floor(((x + 1) * span) / width)
      state.map0[x] = Math.min(band.bin1 - 1, a)
      state.map1[x] = Math.max(state.map0[x] + 1, Math.min(band.bin1, b))
    }
    state.octx.fillStyle = "#000"
    state.octx.fillRect(0, 0, width, rows)
    state.avg = null
    state.peak = null
    state.lutKey = ""
  }

  // New rows since the last frame (all of them after a repaint).
  const total = source.written
  const start = fresh ? Math.max(0, source.count - rows) : Math.max(0, source.count - Math.min(rows, total - state.painted))
  const counts = new Uint32Array(256)
  if (start < source.count) {
    // Follow the noise of the newest rows.
    const seed = fresh || state.noiseDb === null
    const from = seed ? Math.max(start, source.count - 12) : start
    for (let t = from; t < source.count; t += 1) {
      const level = rowNoise(source.row(t), band.bin0, band.bin1, source.range(t), counts) - (spec.noiseBiasDb ?? 0)
      // Slow, so the picture does not pump; a big change (a new band, a
      // different input) is taken at once.
      const jump = state.noiseDb === null || (seed && t === from) || Math.abs(level - state.noiseDb) > 10
      state.noiseDb = jump || state.noiseDb === null ? level : state.noiseDb + (level - state.noiseDb) * 0.04
    }
  }
  const { lo, hi } = dbWindow(view, "waterfall", state.noiseDb)
  if (fresh) state.head = source.live ? rows : 0
  for (let t = start; t < source.count; t += 1) {
    const row = source.row(t)
    const range = source.range(t)
    const lutKey = `${range[0]}|${range[1]}|${lo.toFixed(2)}|${hi.toFixed(2)}`
    if (lutKey !== state.lutKey) {
      buildLut(state.lut, options.palette, range, lo, hi)
      state.lutKey = lutKey
    }
    const lut = state.lut
    const out = state.words
    const map0 = state.map0
    const map1 = state.map1
    for (let x = 0; x < width; x += 1) {
      let v = row[map0[x]]
      for (let b = map0[x] + 1; b < map1[x]; b += 1) if (row[b] > v) v = row[b]
      out[x] = lut[v]
    }
    let y: number
    if (source.live) {
      state.head = (state.head - 1 + rows) % rows
      y = state.head
    } else y = t
    state.octx.putImageData(state.line, 0, y)
  }
  state.key = key
  state.epoch = source.epoch
  state.painted = total

  ctx.imageSmoothingEnabled = false
  ctx.clearRect(0, 0, width, height)
  if (source.live) {
    // Newest line at the top: from the head down, then the wrapped part.
    const top = rows - state.head
    const scale = height / rows
    if (top > 0) ctx.drawImage(state.off, 0, state.head, width, top, 0, 0, width, top * scale)
    if (state.head > 0) ctx.drawImage(state.off, 0, 0, width, state.head, 0, top * scale, width, state.head * scale)
  } else ctx.drawImage(state.off, 0, 0, width, rows, 0, 0, width, height)

  // A short marker at the newest edge for each station. A full-height line
  // would cover the trace it points at.
  const newestOnTop = options.newestOnTop ?? source.live
  ctx.fillStyle = "rgba(240, 162, 2, 0.9)"
  const mark = Math.max(4, 5 * dpr)
  const edge = newestOnTop ? 0 : height
  const tip = newestOnTop ? mark * 1.6 : height - mark * 1.6
  for (const channel of channels) {
    const bin = (channel.frequencyHz - spec.freqMinHz) / spec.binHz
    const x = ((bin - band.bin0) / span) * width
    if (x < 0 || x > width) continue
    ctx.beginPath()
    ctx.moveTo(x - mark, edge)
    ctx.lineTo(x + mark, edge)
    ctx.lineTo(x, tip)
    ctx.closePath()
    ctx.fill()
  }

  if (spectrum) paintSpectrum(spectrum, source, state, view, start, fresh, dpr)
}

function paintSpectrum(canvas: HTMLCanvasElement, source: Source, state: Painter, view: WaterfallView, start: number, fresh: boolean, dpr: number) {
  const width = state.width
  const sw = Math.max(1, Math.floor(canvas.clientWidth * dpr))
  const sh = Math.max(1, Math.floor(canvas.clientHeight * dpr))
  if (canvas.width !== sw) canvas.width = sw
  if (canvas.height !== sh) canvas.height = sh
  const ctx = canvas.getContext("2d")
  if (!ctx) return

  // Average new rows into the trace, per pixel, in dB.
  const alpha = 2 / (Math.max(1, view.averaging) + 1)
  const first = fresh ? Math.max(0, source.count - Math.max(1, view.averaging * 2)) : start
  if (!state.avg || state.avg.length !== width) {
    state.avg = null
    state.peak = null
  }
  for (let t = first; t < source.count; t += 1) {
    const row = source.row(t)
    const [r0, r1] = source.range(t)
    const step = (r1 - r0) / 255
    const avg = state.avg ?? new Float32Array(width)
    const seed = state.avg === null
    for (let x = 0; x < width; x += 1) {
      let v = row[state.map0[x]]
      for (let b = state.map0[x] + 1; b < state.map1[x]; b += 1) if (row[b] > v) v = row[b]
      const db = r0 + v * step
      avg[x] = seed || view.averaging <= 1 ? db : avg[x] + (db - avg[x]) * alpha
    }
    state.avg = avg
  }
  const now = performance.now()
  const dt = state.lastPaint ? Math.min(1, (now - state.lastPaint) / 1000) : 0
  state.lastPaint = now
  const avg = state.avg
  if (!avg) return
  if (view.peakHold) {
    const peak = state.peak ?? Float32Array.from(avg)
    const fall = view.peakDecayDb * dt
    for (let x = 0; x < width; x += 1) peak[x] = Math.max(avg[x], peak[x] - fall)
    state.peak = peak
  } else state.peak = null

  const { lo, hi } = dbWindow(view, "spectrum", state.noiseDb)
  const yOf = (db: number) => sh - ((Math.min(hi, Math.max(lo, db)) - lo) / Math.max(1, hi - lo)) * (sh - 2) - 1
  const xOf = (x: number) => ((x + 0.5) / width) * sw
  ctx.clearRect(0, 0, sw, sh)

  // Grid every 10 dB (20 dB on a tall scale), labelled at the left.
  const gridStep = hi - lo > 90 ? 20 : 10
  ctx.strokeStyle = "rgba(255,255,255,0.08)"
  ctx.fillStyle = "rgba(255,255,255,0.4)"
  ctx.lineWidth = 1
  ctx.font = `${Math.round(9 * dpr)}px ui-monospace, monospace`
  ctx.textBaseline = "top"
  for (let db = Math.ceil(lo / gridStep) * gridStep; db < hi; db += gridStep) {
    const y = Math.round(yOf(db)) + 0.5
    ctx.beginPath()
    ctx.moveTo(0, y)
    ctx.lineTo(sw, y)
    ctx.stroke()
    if (y > 10 * dpr) ctx.fillText(`${db}`, 2 * dpr, y + 1)
  }

  ctx.beginPath()
  for (let x = 0; x < width; x += 1) {
    const px = xOf(x)
    const py = yOf(avg[x])
    if (x === 0) ctx.moveTo(px, py)
    else ctx.lineTo(px, py)
  }
  if (view.specFill) {
    ctx.save()
    ctx.lineTo(sw, sh)
    ctx.lineTo(0, sh)
    ctx.closePath()
    const fill = ctx.createLinearGradient(0, 0, 0, sh)
    fill.addColorStop(0, "rgba(125,255,225,0.45)")
    fill.addColorStop(1, "rgba(125,255,225,0.06)")
    ctx.fillStyle = fill
    ctx.fill()
    ctx.restore()
    ctx.beginPath()
    for (let x = 0; x < width; x += 1) {
      const px = xOf(x)
      const py = yOf(avg[x])
      if (x === 0) ctx.moveTo(px, py)
      else ctx.lineTo(px, py)
    }
  }
  ctx.strokeStyle = "#7dffe1"
  ctx.lineWidth = Math.max(1, dpr)
  ctx.stroke()

  const peak = state.peak
  if (peak) {
    ctx.beginPath()
    for (let x = 0; x < width; x += 1) {
      const px = xOf(x)
      const py = yOf(peak[x])
      if (x === 0) ctx.moveTo(px, py)
      else ctx.lineTo(px, py)
    }
    ctx.strokeStyle = "rgba(255, 196, 92, 0.85)"
    ctx.lineWidth = Math.max(1, dpr * 0.75)
    ctx.stroke()
  }
}

/** Labels for the frequency scale under the waterfall, at round kHz. */
export function frequencyTicks(analysis: Analysis, rfAt: (offsetHz: number) => number, view: WaterfallView = DEFAULT_WATERFALL, target = 7) {
  const spec = analysis.spectrogram
  const band = visibleBins(spec.freqMinHz, spec.binHz, spec.bins, view)
  const leftHz = band.minHz
  const rightHz = band.minHz + (band.bin1 - band.bin0) * spec.binHz
  let left: number
  let right: number
  try {
    left = rfAt(leftHz) / 1000
    right = rfAt(rightHz) / 1000
  } catch {
    left = analysis.dialKhz + leftHz / 1000
    right = analysis.dialKhz + rightHz / 1000
  }
  return niceTicks(left, right, target).map((tick) => ({ label: tick.label, left: `${tick.fraction * 100}%`, khz: tick.khz }))
}
