export const WATERFALL_KEY = "fathom.waterfall"

/** A built-in palette id, or a user palette's id. */
export type PaletteName = string

export type FftWindow = "rectangular" | "hann" | "blackman" | "nuttall"

export const FFT_WINDOWS: { id: FftWindow; label: string }[] = [
  { id: "nuttall", label: "Nuttall (cleanest beside loud signals)" },
  { id: "blackman", label: "Blackman" },
  { id: "hann", label: "Hann" },
  { id: "rectangular", label: "Rectangular (sharpest, most leakage)" },
]

/** 0 is automatic: 2 to 4 Hz bins at the input's rate. */
export const FFT_SIZES = [0, 1024, 2048, 4096, 8192, 16384, 32768, 65536, 131072, 262144, 524288]

export type WaterfallView = {
  palette: PaletteName
  /** Follow the band's noise: the levels below are dB above the noise. */
  autoRange: boolean
  /** Waterfall color range in dBFS, when not following the noise. */
  wfMinDb: number
  wfMaxDb: number
  /** Waterfall color range in dB above the noise. */
  wfAutoMinDb: number
  wfAutoMaxDb: number
  /** Spectrum scale in dBFS, when not following the noise. */
  specMinDb: number
  specMaxDb: number
  /** Spectrum scale in dB above the noise. */
  specAutoMinDb: number
  specAutoMaxDb: number
  specFill: boolean
  peakHold: boolean
  /** How fast the peak trace falls, dB per second. */
  peakDecayDb: number
  /** Spectrum lines averaged. 1 is off. */
  averaging: number
  /** Display FFT length. 0 picks one for the input. */
  fftSize: number
  fftWindow: FftWindow
  /** Noise reduction on the drawn waterfall and spectrum. Decoding never sees it. */
  displayNr: DisplayNr
  /** Dim the haze of key clicks beside a loud station. */
  hideClicks: boolean
  /** Show the peak SNR history of the tuned passband. */
  snrChart: boolean
  /** Waterfall lines per second. */
  rate: number
  zoom: number
  paused: boolean
  history: number
  centerHz: number | null
  /** Show only the part of the spectrum the receiver fills. */
  fit: boolean
  /** That part, measured from the audio. Not saved. */
  band?: { lowHz: number; highHz: number } | null
}

export const DEFAULT_WATERFALL: WaterfallView = {
  palette: "ocean",
  autoRange: true,
  wfMinDb: -130,
  wfMaxDb: -70,
  wfAutoMinDb: -2,
  wfAutoMaxDb: 32,
  specMinDb: -140,
  specMaxDb: -30,
  specAutoMinDb: -10,
  specAutoMaxDb: 60,
  specFill: true,
  peakHold: false,
  peakDecayDb: 10,
  averaging: 3,
  fftSize: 0,
  fftWindow: "nuttall",
  displayNr: "off",
  hideClicks: false,
  snrChart: false,
  rate: 25,
  zoom: 1,
  paused: false,
  history: 400,
  centerHz: null,
  fit: true,
}

export const MAX_ZOOM = 64
/** Waterfall lines per second; the display engine clamps to the same range. */
export const MIN_LINE_RATE = 2
export const MAX_LINE_RATE = 60
/** Zoom stops once this many FFT bins fill the view; past that it only magnifies blocks. */
export const MIN_VISIBLE_BINS = 64

export type DisplayNr = "off" | "low" | "medium" | "high"
export const DISPLAY_NR_LEVELS: DisplayNr[] = ["off", "low", "medium", "high"]

const WINDOWS = new Set<FftWindow>(["rectangular", "hann", "blackman", "nuttall"])

function clamp(value: number, min: number, max: number, fallback: number) {
  return Number.isFinite(value) ? Math.min(max, Math.max(min, value)) : fallback
}

export function readWaterfall(raw: string | null): WaterfallView {
  if (!raw) return { ...DEFAULT_WATERFALL }
  try {
    const parsed = JSON.parse(raw) as Partial<WaterfallView>
    const d = DEFAULT_WATERFALL
    const num = (key: keyof WaterfallView, min: number, max: number) => clamp(Number(parsed[key] ?? d[key]), min, max, d[key] as number)
    const pair = (lowKey: keyof WaterfallView, highKey: keyof WaterfallView, min: number, max: number): [number, number] => {
      const low = num(lowKey, min, max)
      const high = num(highKey, min, max)
      return high - low >= 3 ? [low, high] : [d[lowKey] as number, d[highKey] as number]
    }
    const [wfMinDb, wfMaxDb] = pair("wfMinDb", "wfMaxDb", -200, 20)
    const [wfAutoMinDb, wfAutoMaxDb] = pair("wfAutoMinDb", "wfAutoMaxDb", -40, 120)
    const [specMinDb, specMaxDb] = pair("specMinDb", "specMaxDb", -200, 20)
    const [specAutoMinDb, specAutoMaxDb] = pair("specAutoMinDb", "specAutoMaxDb", -40, 120)
    const size = Number(parsed.fftSize)
    return {
      palette: typeof parsed.palette === "string" && parsed.palette ? parsed.palette : d.palette,
      autoRange: parsed.autoRange !== false,
      wfMinDb,
      wfMaxDb,
      wfAutoMinDb,
      wfAutoMaxDb,
      specMinDb,
      specMaxDb,
      specAutoMinDb,
      specAutoMaxDb,
      specFill: parsed.specFill !== false,
      peakHold: parsed.peakHold === true,
      peakDecayDb: num("peakDecayDb", 0.5, 100),
      averaging: Math.round(num("averaging", 1, 32)),
      fftSize: FFT_SIZES.includes(size) ? size : d.fftSize,
      fftWindow: WINDOWS.has(parsed.fftWindow as FftWindow) ? (parsed.fftWindow as FftWindow) : d.fftWindow,
      displayNr: DISPLAY_NR_LEVELS.includes(parsed.displayNr as DisplayNr) ? (parsed.displayNr as DisplayNr) : d.displayNr,
      hideClicks: parsed.hideClicks === true,
      snrChart: parsed.snrChart === true,
      rate: Math.round(num("rate", MIN_LINE_RATE, MAX_LINE_RATE)),
      zoom: num("zoom", 1, MAX_ZOOM),
      paused: parsed.paused === true,
      history: Math.round(num("history", 60, 2000)),
      centerHz: typeof parsed.centerHz === "number" && Number.isFinite(parsed.centerHz) ? parsed.centerHz : null,
      fit: parsed.fit !== false,
    }
  } catch {
    return { ...DEFAULT_WATERFALL }
  }
}

export function writeWaterfall(view: WaterfallView): string {
  const { band: _band, ...saved } = view
  return JSON.stringify(saved)
}

/** What the levels count from, in dBFS: the noise when they follow it, else 0. */
export function levelBase(view: WaterfallView, noiseDb: number | null): number {
  return view.autoRange && noiseDb !== null && Number.isFinite(noiseDb) ? noiseDb : 0
}

/** Color range of the waterfall, or scale of the spectrum, in dBFS. */
export function dbWindow(view: WaterfallView, which: "waterfall" | "spectrum", noiseDb: number | null): { lo: number; hi: number } {
  if (view.autoRange && noiseDb !== null && Number.isFinite(noiseDb)) {
    return which === "waterfall"
      ? { lo: noiseDb + view.wfAutoMinDb, hi: noiseDb + view.wfAutoMaxDb }
      : { lo: noiseDb + view.specAutoMinDb, hi: noiseDb + view.specAutoMaxDb }
  }
  return which === "waterfall" ? { lo: view.wfMinDb, hi: view.wfMaxDb } : { lo: view.specMinDb, hi: view.specMaxDb }
}

export type VisibleBins = { bin0: number; bin1: number; minHz: number }

/** Zoomed frequency window. Zoom 1 is the whole passband. */
export function visibleBins(freqMinHz: number, binHz: number, bins: number, view: WaterfallView): VisibleBins {
  // The base window is the whole passband, or the occupied part of it when
  // fitting. Zoom and center then work inside that window.
  let base0 = 0
  let base1 = bins
  if (view.fit && view.band && binHz > 0) {
    base0 = Math.max(0, Math.min(bins - 1, Math.floor((view.band.lowHz - freqMinHz) / binHz)))
    base1 = Math.max(base0 + 1, Math.min(bins, Math.ceil((view.band.highHz - freqMinHz) / binHz)))
  }
  const baseSpan = base1 - base0
  const spanBins = Math.max(Math.min(baseSpan, MIN_VISIBLE_BINS), Math.round(baseSpan / Math.max(1, view.zoom)))
  const baseStartHz = freqMinHz + base0 * binHz
  const baseEndHz = freqMinHz + base1 * binHz
  const midHz = view.centerHz ?? (baseStartHz + baseEndHz) / 2
  let startHz = midHz - (spanBins * binHz) / 2
  if (startHz < baseStartHz) startHz = baseStartHz
  if (startHz + spanBins * binHz > baseEndHz) startHz = Math.max(baseStartHz, baseEndHz - spanBins * binHz)
  const bin0 = Math.max(0, Math.min(bins - 1, Math.floor((startHz - freqMinHz) / binHz)))
  const bin1 = Math.max(bin0 + 1, Math.min(bins, bin0 + spanBins))
  return { bin0, bin1, minHz: freqMinHz + bin0 * binHz }
}

/** Where an offset falls across the visible window, 0 to 1, or null if off screen. */
export function fractionInView(offsetHz: number, freqMinHz: number, binHz: number, bins: number, view: WaterfallView) {
  const window = visibleBins(freqMinHz, binHz, bins, view)
  const width = (window.bin1 - window.bin0) * binHz
  if (!(width > 0)) return null
  const fraction = (offsetHz - window.minHz) / width
  return fraction < 0 || fraction > 1 ? null : fraction
}

export function offsetHzInView(fraction: number, freqMinHz: number, binHz: number, bins: number, view: WaterfallView) {
  const window = visibleBins(freqMinHz, binHz, bins, view)
  const clamped = Math.min(1, Math.max(0, fraction))
  return window.minHz + clamped * (window.bin1 - window.bin0) * binHz
}

/** Arrow-key step. Shift is the coarser 50 Hz nudge. */
export function nudgeHz(shiftKey: boolean) {
  return shiftKey ? 50 : 10
}

/**
 * Round frequencies to label across the view. `leftKhz` and `rightKhz` are
 * the RF at the view's edges (either way round: lower sideband runs
 * backwards). Steps are 1, 2 or 5 times a power of ten, about `target` labels.
 */
export function niceTicks(leftKhz: number, rightKhz: number, target = 7): { khz: number; fraction: number; label: string }[] {
  const width = rightKhz - leftKhz
  if (!Number.isFinite(width) || Math.abs(width) < 1e-6) return []
  const raw = Math.abs(width) / Math.max(1, target)
  const power = 10 ** Math.floor(Math.log10(raw))
  const step = [1, 2, 5, 10].map((m) => m * power).find((s) => s >= raw) ?? 10 * power
  const low = Math.min(leftKhz, rightKhz)
  const high = Math.max(leftKhz, rightKhz)
  const decimals = Math.max(0, Math.min(3, -Math.floor(Math.log10(step) + 1e-9)))
  const ticks: { khz: number; fraction: number; label: string }[] = []
  for (let k = Math.ceil(low / step - 1e-9); k * step <= high + 1e-9; k += 1) {
    const khz = k * step
    const fraction = (khz - leftKhz) / width
    if (fraction < 0.02 || fraction > 0.98) continue
    ticks.push({ khz, fraction, label: khz.toFixed(decimals) })
  }
  return ticks
}

/**
 * Zoom by `factor` keeping the frequency under the pointer (`fraction`
 * across the view) where it is. Zoom 1 shows the whole window again.
 */
/**
 * The deepest zoom that still shows MIN_VISIBLE_BINS bins: MAX_ZOOM with a
 * fine FFT, less with a coarse one (a small FFT at a low sample rate).
 */
export function zoomLimit(freqMinHz: number, binHz: number, bins: number, view: WaterfallView) {
  const whole = visibleBins(freqMinHz, binHz, bins, { ...view, zoom: 1, centerHz: null })
  return Math.max(1, Math.min(MAX_ZOOM, (whole.bin1 - whole.bin0) / MIN_VISIBLE_BINS))
}

export function zoomAt(view: WaterfallView, fraction: number, factor: number, freqMinHz: number, binHz: number, bins: number): Pick<WaterfallView, "zoom" | "centerHz"> {
  const zoom = Math.min(zoomLimit(freqMinHz, binHz, bins, view), Math.max(1, view.zoom * factor))
  if (zoom <= 1.0001) return { zoom: 1, centerHz: null }
  const window = visibleBins(freqMinHz, binHz, bins, view)
  const width = (window.bin1 - window.bin0) * binHz
  const f = Math.min(1, Math.max(0, fraction))
  const hz = window.minHz + f * width
  const next = width * (view.zoom / zoom)
  return { zoom, centerHz: hz - f * next + next / 2 }
}

/** Slide a zoomed view by `share` of its width (negative: lower). */
export function panBy(view: WaterfallView, share: number, freqMinHz: number, binHz: number, bins: number): Pick<WaterfallView, "centerHz"> {
  const window = visibleBins(freqMinHz, binHz, bins, view)
  const width = (window.bin1 - window.bin0) * binHz
  return { centerHz: window.minHz + width / 2 + share * width }
}
