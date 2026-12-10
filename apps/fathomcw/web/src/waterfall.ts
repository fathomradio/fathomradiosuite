import type { Analysis, Channel, Spectrogram } from "./types"
import { spotKhz, type TuneSettings } from "./tune"
import { scaleSample, visibleBins, type PaletteName, type WaterfallView, DEFAULT_WATERFALL } from "./waterfall-view"

const MAX_PAINT_COLUMNS = 1200

function fitSpectrogram(spec: Spectrogram): Spectrogram {
  if (spec.columnCount <= MAX_PAINT_COLUMNS || spec.bins === 0) return spec
  const group = Math.ceil(spec.columnCount / MAX_PAINT_COLUMNS)
  const cols = Math.ceil(spec.columnCount / group)
  const columns = new Array<number>(cols * spec.bins)
  for (let column = 0; column < cols; column += 1) {
    const start = column * group
    const end = Math.min(spec.columnCount, start + group)
    for (let bin = 0; bin < spec.bins; bin += 1) {
      let peak = 0
      for (let frame = start; frame < end; frame += 1) {
        peak = Math.max(peak, spec.columns[frame * spec.bins + bin] ?? 0)
      }
      columns[column * spec.bins + bin] = peak
    }
  }
  return { ...spec, hop: spec.hop * group, columns, columnCount: cols }
}

const OCEAN: [number, number, number][] = [
  [4, 8, 14],
  [8, 28, 72],
  [12, 92, 140],
  [40, 180, 150],
  [230, 190, 40],
  [255, 246, 214],
]

function paletteColor(t: number, palette: PaletteName): [number, number, number] {
  const stops =
    palette === "heat"
      ? ([
          [0, 0, 0],
          [120, 0, 0],
          [220, 70, 0],
          [255, 200, 40],
          [255, 255, 236],
        ] as [number, number, number][])
      : palette === "gray"
        ? ([
            [8, 10, 12],
            [255, 255, 255],
          ] as [number, number, number][])
        : palette === "red"
          ? // Night: only red, so the operator keeps their dark adaptation.
            ([
              [2, 0, 0],
              [60, 0, 0],
              [150, 10, 0],
              [230, 60, 30],
              [255, 170, 140],
            ] as [number, number, number][])
          : OCEAN
  const x = Math.min(0.999, Math.max(0, t)) * (stops.length - 1)
  const i = Math.floor(x)
  const f = x - i
  const a = stops[i]
  const b = stops[i + 1]
  return [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, a[2] + (b[2] - a[2]) * f]
}

type Frame = {
  key: string
  width: number
  height: number
  pixels: Uint8ClampedArray
}

const frames = new WeakMap<HTMLCanvasElement, Frame>()

function paintSamples(
  pixels: Uint8ClampedArray,
  columns: ArrayLike<number>,
  bins: number,
  bin0: number,
  span: number,
  row0: number,
  row1: number,
  view: WaterfallView,
  hold: Float32Array,
) {
  for (let t = row0; t < row1; t += 1) {
    for (let i = 0; i < span; i += 1) {
      const sample = scaleSample((columns[t * bins + bin0 + i] ?? 0) / 255, view)
      if (sample > hold[i]) hold[i] = sample
      const [r, g, b] = paletteColor(sample, view.palette)
      const px = (t * span + i) * 4
      pixels[px] = r
      pixels[px + 1] = g
      pixels[px + 2] = b
      pixels[px + 3] = 255
    }
  }
}

export function paintPassband(
  canvas: HTMLCanvasElement,
  spectrum: HTMLCanvasElement,
  analysis: Analysis,
  channels: Channel[],
  view: WaterfallView = DEFAULT_WATERFALL,
  fresh: number | "all" = "all",
  /** Live: newest row at the top, so the waterfall runs downward. Offline keeps time running down the page. */
  newestOnTop = false,
) {
  const spec = fitSpectrogram(analysis.spectrogram)
  const bins = spec.bins
  const cols = spec.columnCount
  if (!bins || !cols || spec.columns.length < bins * cols) return
  const band = visibleBins(spec.freqMinHz, spec.binHz, bins, view)
  const span = band.bin1 - band.bin0
  const key = `${view.floor}|${view.range}|${view.palette}|${band.bin0}|${span}`
  const previous = frames.get(canvas)
  const hold = new Float32Array(span)
  let pixels: Uint8ClampedArray
  const rowBytes = span * 4
  const reusable =
    fresh !== "all" &&
    previous &&
    previous.key === key &&
    previous.width === span &&
    fresh < cols &&
    previous.height > 0 &&
    (previous.height === cols || previous.height + fresh === cols)
  if (reusable && previous) {
    pixels = new Uint8ClampedArray(span * cols * 4)
    const growing = previous.height + fresh === cols
    const keep = growing ? previous.height : Math.max(0, previous.height - fresh)
    const srcRow = growing ? 0 : fresh
    if (keep > 0) pixels.set(previous.pixels.subarray(srcRow * rowBytes, (srcRow + keep) * rowBytes), 0)
    for (let t = 0; t < keep; t += 1) {
      for (let i = 0; i < span; i += 1) {
        const sample = scaleSample((spec.columns[t * bins + band.bin0 + i] ?? 0) / 255, view)
        if (sample > hold[i]) hold[i] = sample
      }
    }
    paintSamples(pixels, spec.columns, bins, band.bin0, span, keep, cols, view, hold)
  } else {
    pixels = new Uint8ClampedArray(span * cols * 4)
    paintSamples(pixels, spec.columns, bins, band.bin0, span, 0, cols, view, hold)
  }
  frames.set(canvas, { key, width: span, height: cols, pixels })

  const dpr = window.devicePixelRatio || 1
  const width = Math.max(1, Math.floor(canvas.clientWidth * dpr))
  const height = Math.max(1, Math.floor(canvas.clientHeight * dpr))
  if (canvas.width !== width) canvas.width = width
  if (canvas.height !== height) canvas.height = height
  const ctx = canvas.getContext("2d")
  if (!ctx) return
  const off = document.createElement("canvas")
  off.width = span
  off.height = cols
  const octx = off.getContext("2d")
  if (!octx) return
  const image = octx.createImageData(span, cols)
  image.data.set(pixels)
  octx.putImageData(image, 0, 0)
  ctx.imageSmoothingEnabled = false
  if (newestOnTop) {
    ctx.save()
    ctx.translate(0, height)
    ctx.scale(1, -1)
    ctx.drawImage(off, 0, 0, width, height)
    ctx.restore()
  } else ctx.drawImage(off, 0, 0, width, height)

  // A short marker at the newest edge for each station. A full-height line
  // would cover the trace it points at.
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

  const sw = Math.max(1, Math.floor(spectrum.clientWidth * dpr))
  const sh = Math.max(1, Math.floor(spectrum.clientHeight * dpr))
  spectrum.width = sw
  spectrum.height = sh
  const sctx = spectrum.getContext("2d")
  if (!sctx) return
  sctx.clearRect(0, 0, sw, sh)
  sctx.strokeStyle = "#7dffe1"
  sctx.lineWidth = Math.max(1, dpr)
  // Live spectrum: the newest few rows, not the peak over the whole history
  // (that version barely moved and looked frozen).
  const LIVE_ROWS = 3
  const live = new Float32Array(span)
  for (let t = Math.max(0, cols - LIVE_ROWS); t < cols; t += 1) {
    for (let i = 0; i < span; i += 1) {
      const sample = scaleSample((spec.columns[t * bins + band.bin0 + i] ?? 0) / 255, view)
      if (sample > live[i]) live[i] = sample
    }
  }
  sctx.beginPath()
  for (let i = 0; i < span; i += 1) {
    const x = (i / Math.max(1, span - 1)) * sw
    const y = sh - live[i] * (sh - 4) - 2
    if (i === 0) sctx.moveTo(x, y)
    else sctx.lineTo(x, y)
  }
  sctx.stroke()
}

export function frequencyTicks(analysis: Analysis, tune: TuneSettings, count = 6, view: WaterfallView = DEFAULT_WATERFALL) {
  const spec = analysis.spectrogram
  const band = visibleBins(spec.freqMinHz, spec.binHz, spec.bins, view)
  const span = Math.max(1, band.bin1 - band.bin0)
  const ticks: { label: string; left: string }[] = []
  for (let i = 0; i < count; i += 1) {
    const bin = band.bin0 + Math.round(((i + 0.5) / count) * (span - 1))
    const hz = spec.freqMinHz + (bin + 0.5) * spec.binHz
    let label = ""
    try {
      label = spotKhz(analysis.dialKhz * 1000, hz, tune).toFixed(1)
    } catch {
      label = (analysis.dialKhz + hz / 1000).toFixed(1)
    }
    ticks.push({ label, left: `${((bin - band.bin0 + 0.5) / span) * 100}%` })
  }
  return ticks
}
