export const WATERFALL_KEY = "fathom.waterfall"

export type PaletteName = "ocean" | "heat" | "gray"

export type WaterfallView = {
  floor: number
  range: number
  palette: PaletteName
  zoom: number
  speed: number
  paused: boolean
  history: number
  centerHz: number | null
}

export const DEFAULT_WATERFALL: WaterfallView = {
  floor: 0,
  range: 1,
  palette: "ocean",
  zoom: 1,
  speed: 1,
  paused: false,
  history: 360,
  centerHz: null,
}

const PALETTES = new Set<PaletteName>(["ocean", "heat", "gray"])

function clamp(value: number, min: number, max: number, fallback: number) {
  return Number.isFinite(value) ? Math.min(max, Math.max(min, value)) : fallback
}

export function readWaterfall(raw: string | null): WaterfallView {
  if (!raw) return { ...DEFAULT_WATERFALL }
  try {
    const parsed = JSON.parse(raw) as Partial<WaterfallView>
    const palette = PALETTES.has(parsed.palette as PaletteName) ? (parsed.palette as PaletteName) : DEFAULT_WATERFALL.palette
    return {
      floor: clamp(Number(parsed.floor), 0, 0.9, DEFAULT_WATERFALL.floor),
      range: clamp(Number(parsed.range), 0.05, 1, DEFAULT_WATERFALL.range),
      palette,
      zoom: clamp(Number(parsed.zoom), 1, 16, DEFAULT_WATERFALL.zoom),
      speed: clamp(Number(parsed.speed), 1, 8, DEFAULT_WATERFALL.speed),
      paused: parsed.paused === true,
      history: Math.round(clamp(Number(parsed.history), 60, 2000, DEFAULT_WATERFALL.history)),
      centerHz: typeof parsed.centerHz === "number" && Number.isFinite(parsed.centerHz) ? parsed.centerHz : null,
    }
  } catch {
    return { ...DEFAULT_WATERFALL }
  }
}

export function writeWaterfall(view: WaterfallView): string {
  return JSON.stringify(view)
}

export type VisibleBins = { bin0: number; bin1: number; minHz: number }

/** Zoomed frequency window. Zoom 1 is the whole passband. */
export function visibleBins(freqMinHz: number, binHz: number, bins: number, view: WaterfallView): VisibleBins {
  const spanBins = Math.max(1, Math.round(bins / Math.max(1, view.zoom)))
  const midHz = view.centerHz ?? freqMinHz + (bins * binHz) / 2
  let startHz = midHz - (spanBins * binHz) / 2
  const fullEnd = freqMinHz + bins * binHz
  if (startHz < freqMinHz) startHz = freqMinHz
  if (startHz + spanBins * binHz > fullEnd) startHz = Math.max(freqMinHz, fullEnd - spanBins * binHz)
  const bin0 = Math.max(0, Math.min(bins - 1, Math.floor((startHz - freqMinHz) / binHz)))
  const bin1 = Math.max(bin0 + 1, Math.min(bins, bin0 + spanBins))
  return { bin0, bin1, minHz: freqMinHz + bin0 * binHz }
}

export function offsetHzInView(fraction: number, freqMinHz: number, binHz: number, bins: number, view: WaterfallView) {
  const window = visibleBins(freqMinHz, binHz, bins, view)
  const clamped = Math.min(1, Math.max(0, fraction))
  return window.minHz + clamped * (window.bin1 - window.bin0) * binHz
}

/** Map a 0–1 waterfall sample through floor and contrast. */
export function scaleSample(sample: number, view: WaterfallView) {
  const lifted = (sample - view.floor) / view.range
  return Math.min(1, Math.max(0, lifted))
}

/** Arrow-key step. Shift is the coarser 50 Hz nudge. */
export function nudgeHz(shiftKey: boolean) {
  return shiftKey ? 50 : 10
}
