// Waterfall and spectrum painter.
//
// The waterfall keeps its own image, one line per spectrum row, as wide as
// the canvas is in device pixels. Each frame only the new rows are added; the
// rest of the image is reused, so the cost of a frame does not grow with the
// history or the screen size.
//
// The body is drawn by the GPU (WebGL2, see `GlBody` in @fathom/waterfall) or the CPU. The
// GPU keeps the rows as bytes and colors them as it draws, so a palette or
// level change costs nothing. While the levels follow the noise, each row is
// stored relative to the noise when it was drawn, so a later change of the
// noise leaves it as it is. The CPU colors each new row through a lookup
// table into an off-screen canvas and draws that in two pieces. Auto uses the
// GPU unless there is no WebGL2, the renderer is software, or its first frames
// are slower than the CPU's; a lost GPU context hands over to the CPU, which
// repaints from the stored rows. The spectrum and the station markers are
// always drawn with the 2D canvas, on top.

import type { Analysis, Channel, Spectrogram } from "./types"
import { LEGACY_RANGE, type ColumnRing } from "./column-ring.ts"
import type { WaterfallRenderer } from "./prefs"
import { shownLines } from "./rewind.ts"
import { GlBody, isSoftwareRenderer, probeGpu, type RendererStatus } from "@fathom/waterfall"
import { dbWindow, levelBase, niceTicks, visibleBins, type WaterfallView, DEFAULT_WATERFALL } from "./waterfall-view.ts"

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
  /** Lines the picture has room for. */
  room: number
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

function ringSource(ring: ColumnRing, lines: number, anchor: number | null): Source {
  const { count, back, at } = shownLines(ring, lines, anchor)
  const first = ring.length - back - count
  return {
    bins: ring.bins,
    count,
    row: (t) => ring.row(first + t),
    range: (t) => ring.range(first + t),
    written: at,
    epoch: `ring|${ring.epoch}|${back ? at : "live"}`,
    live: true,
    room: Math.max(1, Math.min(ring.capacity, Math.round(lines))),
  }
}

function sourceOf(spec: Spectrogram, lines: number, anchor: number | null): Source | null {
  if (spec.ring) return spec.ring.bins === spec.bins && spec.ring.length > 0 ? ringSource(spec.ring, lines, anchor) : null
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
    room: count,
  }
  staticSources.set(spec, source)
  return source
}

type CpuBody = {
  off: HTMLCanvasElement
  octx: CanvasRenderingContext2D
  line: ImageData
  words: Uint32Array
}

type Painter = {
  key: string
  epoch: string
  painted: number
  width: number
  rows: number
  /** The off-screen image the CPU draws into; none while the GPU draws. */
  cpu: CpuBody | null
  /** One line of bytes, one per screen column, for the GPU. */
  cols: Uint8Array
  /** Newest line's row in the image or the GPU ring (live). */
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

// --- Which renderer draws the body ------------------------------------------

/** Frames timed on each renderer before auto picks one. */
const PROBE_FRAMES = 12
/** A probe phase that cannot collect its frames in this long ends anyway. */
const PROBE_MS = 3000

type Render = {
  choice: WaterfallRenderer
  glCanvas: HTMLCanvasElement | null
  body: GlBody | null
  active: "gpu" | "cpu"
  /** The GPU's name, or why the CPU draws. */
  detail: string
  phase: "cpu-probe" | "gpu-probe" | "settled"
  phaseStart: number
  cpuTimes: number[]
  gpuTimes: number[]
  /** The window does not fit in one GPU texture, so the CPU draws for now. */
  tooLarge: boolean
  /** Changes whenever what rendererStatus reports may have changed. */
  stamp: number
  onChange?: () => void
}

let stamps = 0

const renders = new WeakMap<HTMLCanvasElement, Render>()
const glBodies = new WeakMap<HTMLCanvasElement, GlBody>()
const glOwners = new WeakMap<HTMLCanvasElement, Render>()
const glWatched = new WeakSet<HTMLCanvasElement>()

export type { RendererStatus }

/** A number that changes whenever rendererStatus(canvas) may give a different answer. */
export function rendererStamp(canvas: HTMLCanvasElement | null): number {
  return (canvas && renders.get(canvas)?.stamp) ?? 0
}

/** What draws the waterfall on `canvas` now, for Settings and Diagnostics. */
export function rendererStatus(canvas: HTMLCanvasElement | null): RendererStatus | null {
  const r = canvas ? renders.get(canvas) : undefined
  if (!r) return null
  if (r.tooLarge && r.active === "gpu") return { setting: r.choice, active: "cpu", detail: "the window is larger than the GPU's biggest texture", measuring: false }
  return { setting: r.choice, active: r.active, detail: r.detail, measuring: r.phase !== "settled" }
}

function median(values: number[]) {
  const sorted = [...values].sort((a, b) => a - b)
  return sorted.length ? sorted[Math.floor(sorted.length / 2)] : 0
}

function watchContext(glCanvas: HTMLCanvasElement) {
  if (glWatched.has(glCanvas)) return
  glWatched.add(glCanvas)
  glCanvas.addEventListener("webglcontextlost", (event) => {
    // Without this the browser never gives the context back.
    event.preventDefault()
    const body = glBodies.get(glCanvas)
    if (body) body.lost = true
    const r = glOwners.get(glCanvas)
    if (!r || r.choice === "cpu") return
    r.body = null
    r.active = "cpu"
    r.phase = "settled"
    r.detail = "the GPU context was lost"
    r.stamp = ++stamps
    glCanvas.style.visibility = "hidden"
    r.onChange?.()
  })
  glCanvas.addEventListener("webglcontextrestored", () => {
    // The restored context has none of the old textures; a new body is built
    // the next time the setting asks for the GPU.
    glBodies.delete(glCanvas)
  })
}

/** Give back the GPU memory of a canvas the CPU is drawing for. */
function releaseGl(glCanvas: HTMLCanvasElement | null) {
  if (!glCanvas) return
  const body = glBodies.get(glCanvas)
  if (body && !body.lost && body.rows > 1) body.resize(1, 1)
  glCanvas.width = 1
  glCanvas.height = 1
  glCanvas.style.visibility = "hidden"
}

function openBody(glCanvas: HTMLCanvasElement, strict: boolean): GlBody | string {
  const cached = glBodies.get(glCanvas)
  if (cached) return cached.lost || cached.gl.isContextLost() ? "the GPU context was lost" : cached
  const opened = GlBody.open(glCanvas, strict)
  if ("error" in opened) return opened.error
  glBodies.set(glCanvas, opened.body)
  return opened.body
}

function renderFor(canvas: HTMLCanvasElement, options: PaintOptions): Render {
  const choice = options.renderer ?? "cpu"
  const glCanvas = options.glCanvas ?? null
  const old = renders.get(canvas)
  if (old && old.choice === choice && old.glCanvas === glCanvas) {
    old.onChange = options.onRendererChange
    return old
  }
  const r: Render = {
    choice,
    glCanvas,
    body: null,
    active: "cpu",
    detail: "",
    phase: "settled",
    phaseStart: performance.now(),
    cpuTimes: [],
    gpuTimes: [],
    tooLarge: false,
    stamp: ++stamps,
    onChange: options.onRendererChange,
  }
  if (choice === "cpu") {
    r.detail = "set to CPU"
    releaseGl(glCanvas)
  }
  else if (!glCanvas) r.detail = "no GPU surface"
  else {
    watchContext(glCanvas)
    glOwners.set(glCanvas, r)
    const gpu = choice === "auto" ? probeGpu() : null
    const opened =
      gpu && "error" in gpu ? gpu.error : gpu && isSoftwareRenderer(gpu.renderer) ? `software renderer (${gpu.renderer})` : openBody(glCanvas, choice === "auto")
    if (typeof opened === "string") {
      r.detail = opened
      releaseGl(glCanvas)
    } else if (choice === "auto" && isSoftwareRenderer(opened.renderer)) {
      r.detail = `software renderer (${opened.renderer})`
      releaseGl(glCanvas)
    } else {
      r.body = opened
      r.detail = opened.renderer
      if (choice === "gpu") r.active = "gpu"
      else r.phase = "cpu-probe"
    }
  }
  renders.set(canvas, r)
  return r
}

/** Count a frame's body time toward auto's choice, and switch when the probe is done. */
function probe(r: Render, ms: number, timed: boolean) {
  if (r.phase === "settled") return
  const now = performance.now()
  if (timed) (r.phase === "cpu-probe" ? r.cpuTimes : r.gpuTimes).push(ms)
  const times = r.phase === "cpu-probe" ? r.cpuTimes : r.gpuTimes
  if (times.length < PROBE_FRAMES && now - r.phaseStart < PROBE_MS) return
  r.stamp = ++stamps
  if (r.phase === "cpu-probe") {
    r.phase = "gpu-probe"
    r.active = "gpu"
    r.phaseStart = now
    return
  }
  r.phase = "settled"
  const cpu = median(r.cpuTimes)
  const gpu = median(r.gpuTimes)
  // The GPU frames include a wait for the GPU to finish, which the CPU frames
  // never pay, so the GPU has to be clearly slower to lose.
  if (r.cpuTimes.length >= PROBE_FRAMES / 2 && r.gpuTimes.length >= PROBE_FRAMES / 2 && gpu > cpu * 1.5 + 1) {
    r.active = "cpu"
    r.detail = `${r.body?.renderer ?? "the GPU"} was slower than the CPU (${gpu.toFixed(1)} ms against ${cpu.toFixed(1)} ms a frame)`
    r.body = null
    releaseGl(r.glCanvas)
  }
  r.onChange?.()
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
  /** Which line of the ring is at the top while the picture is scrolled back (see rewind.ts). */
  anchor?: number | null
  /** Packed palette colors, weakest first (see paletteWords). */
  palette: Uint32Array
  paletteId: string
  /** What draws the body. Without a GPU canvas the CPU always does. */
  renderer?: WaterfallRenderer
  /** A canvas under `canvas`, the same size, for WebGL2. `canvas` keeps the markers on top. */
  glCanvas?: HTMLCanvasElement | null
  /** Called when the renderer changes on its own (auto's choice, a lost GPU context). */
  onRendererChange?: () => void
}

function cpuBody(state: Painter, width: number, rows: number): CpuBody | null {
  const have = state.cpu
  if (have && have.off.width === width && have.off.height === rows) return have
  const off = have?.off ?? document.createElement("canvas")
  off.width = width
  off.height = rows
  const octx = off.getContext("2d")
  if (!octx) return null
  const line = octx.createImageData(width, 1)
  state.cpu = { off, octx, line, words: new Uint32Array(line.data.buffer) }
  return state.cpu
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
  const source = sourceOf(spec, view.history, options.anchor ?? null)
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

  const rows = source.room
  const render = renderFor(canvas, options)
  const tooLarge = !!render.body && !render.body.fits(width, rows)
  if (tooLarge !== render.tooLarge) {
    render.tooLarge = tooLarge
    render.stamp = ++stamps
  }
  const gl = render.active === "gpu" && render.body && !render.tooLarge ? render.body : null
  const glCanvas = render.glCanvas
  if (glCanvas) {
    const shown = gl ? "visible" : "hidden"
    if (glCanvas.style.visibility !== shown) glCanvas.style.visibility = shown
  }
  // The GPU applies the palette and the levels as it draws, so only the CPU
  // has to color the history again when they change. The GPU's rows are stored
  // from the noise or from 0 dBFS, so it repaints when that changes.
  const manual = view.autoRange ? `auto|${view.wfAutoMinDb}|${view.wfAutoMaxDb}` : `fixed|${view.wfMinDb}|${view.wfMaxDb}`
  const looks = gl ? `gpu|${view.autoRange}` : `cpu|${options.paletteId}|${manual}`
  const key = `${width}|${rows}|${bins}|${band.bin0}|${span}|${source.live}|${looks}`
  let p = painters.get(canvas)
  const fresh = !p || p.key !== key || p.epoch !== source.epoch || source.written < p.painted || (!!gl && (gl.width !== width || gl.rows !== rows))
  if (!p || p.width !== width || p.rows !== rows) {
    p = {
      key: "",
      epoch: "",
      painted: 0,
      width,
      rows,
      cpu: p?.cpu ?? null,
      cols: new Uint8Array(width),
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
    painters.set(canvas, p)
  }
  const state = p
  const cpu = gl ? null : cpuBody(state, width, rows)
  // Only one image is kept: the GPU's ring or the CPU's canvas.
  if (gl) state.cpu = null
  else if (!cpu) return
  if (fresh) {
    // Which bins land on each pixel: the loudest of several when zoomed out,
    // the nearest when zoomed in.
    for (let x = 0; x < width; x += 1) {
      const a = band.bin0 + Math.floor((x * span) / width)
      const b = band.bin0 + Math.floor(((x + 1) * span) / width)
      state.map0[x] = Math.min(band.bin1 - 1, a)
      state.map1[x] = Math.max(state.map0[x] + 1, Math.min(band.bin1, b))
    }
    if (cpu) {
      cpu.octx.fillStyle = "#000"
      cpu.octx.fillRect(0, 0, width, rows)
    }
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
  const began = performance.now()
  if (fresh) state.head = source.live ? rows : 0
  const map0 = state.map0
  const map1 = state.map1
  if (gl) {
    if (glCanvas && (glCanvas.width !== width || glCanvas.height !== height)) {
      glCanvas.width = width
      glCanvas.height = height
    }
    gl.setPalette(options.paletteId, options.palette)
    const base = levelBase(view, state.noiseDb)
    // A repaint uploads the whole ring at once; after that, one row per line.
    const whole = fresh ? new Uint8Array(width * rows) : null
    const ranges = fresh ? new Float32Array(rows * 2) : null
    if (fresh) gl.resize(width, rows)
    for (let t = start; t < source.count; t += 1) {
      const row = source.row(t)
      let y: number
      if (source.live) {
        state.head = (state.head - 1 + rows) % rows
        y = state.head
      } else y = t
      const line = whole ? whole.subarray(y * width, (y + 1) * width) : state.cols
      for (let x = 0; x < width; x += 1) {
        let v = row[map0[x]]
        for (let b = map0[x] + 1; b < map1[x]; b += 1) if (row[b] > v) v = row[b]
        line[x] = v
      }
      const [low, high] = source.range(t)
      if (ranges) {
        ranges[y * 2] = low - base
        ranges[y * 2 + 1] = high - base
      } else gl.putRow(y, line, [low - base, high - base])
    }
    if (whole && ranges) gl.putAll(whole, ranges)
    gl.draw(state.head % rows, lo - base, hi - base)
    if (render.phase === "gpu-probe") gl.finish()
  } else if (cpu) {
    for (let t = start; t < source.count; t += 1) {
      const row = source.row(t)
      const range = source.range(t)
      const lutKey = `${range[0]}|${range[1]}|${lo.toFixed(2)}|${hi.toFixed(2)}`
      if (lutKey !== state.lutKey) {
        buildLut(state.lut, options.palette, range, lo, hi)
        state.lutKey = lutKey
      }
      const lut = state.lut
      const out = cpu.words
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
      cpu.octx.putImageData(cpu.line, 0, y)
    }
  }
  state.key = key
  state.epoch = source.epoch
  state.painted = total

  ctx.imageSmoothingEnabled = false
  ctx.clearRect(0, 0, width, height)
  if (cpu) {
    if (source.live) {
      // Newest line at the top: from the head down, then the wrapped part.
      const top = rows - state.head
      const scale = height / rows
      if (top > 0) ctx.drawImage(cpu.off, 0, state.head, width, top, 0, 0, width, top * scale)
      if (state.head > 0) ctx.drawImage(cpu.off, 0, 0, width, state.head, 0, top * scale, width, state.head * scale)
    } else ctx.drawImage(cpu.off, 0, 0, width, rows, 0, 0, width, height)
  }
  probe(render, performance.now() - began, !fresh)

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
