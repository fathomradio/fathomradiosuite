// What the recording view works out. No DOM, no audio device and no files here.

/** One capture segment, as `Workspace.info` in the WebAssembly package gives it. */
export interface Segment { start: number; centerHz: number | null; utcMs: number | null; gainDb: number | null; lost: boolean }
export interface Info { rate: number; format: string; sampleBytes: number; segments: Segment[] }
/** What the header or the name of a WAV file says. Bytes are those in the file. */
export interface WaveInfo { centerHz: number | null; dataStart: number; sampleBytes: number; samples: number; cutShort: boolean }

export type Mode = "am" | "ams" | "fm" | "wfm" | "usb" | "lsb" | "cw"
export interface Receiver {
  id: number
  dialHz: number
  widthHz: number
  mode: Mode
  squelch: boolean
  blanker: boolean
  reduceDb: number
  /** FM broadcast: treble set for 75 µs. */
  us75: boolean
  /** A broadcast station: no stereo. */
  mono: boolean
  volume: number
  muted: boolean
}

export const MODES: Record<Mode, { name: string; widthHz: number }> = {
  am: { name: "AM", widthHz: 6000 },
  ams: { name: "AM stereo", widthHz: 10000 },
  fm: { name: "FM", widthHz: 12500 },
  wfm: { name: "FM broadcast", widthHz: 200000 },
  usb: { name: "USB", widthHz: 2700 },
  lsb: { name: "LSB", widthHz: 2700 },
  cw: { name: "CW", widthHz: 500 },
}

/** Modes heard on two channels. */
export const isStereo = (mode: Mode) => mode === "wfm" || mode === "ams"

/** What a receiver noticed: its squelch, or that it is outside the capture there. */
export interface Heard { id: number; sample: number; state: "open" | "closed" | "outside"; snrDb?: number }

/** Columns and lines the waterfall is computed at. */
export const COLUMNS = 1024
export const LINES = 400

/** The segment that holds a sample. */
export function segmentAt(info: Info, sample: number): Segment {
  let found = info.segments[0]!
  for (const s of info.segments) if (s.start <= sample) found = s
  return found
}

/** Part of the capture shown: offsets from its centre in Hz, and capture samples. */
export interface View { low: number; high: number; from: number; to: number }

/** Zoom about `around`, never past the edges of the capture. */
export function zoomed(view: View, rate: number, factor: number, around: number): View {
  const span = Math.min(rate, Math.max(rate / 1024, (view.high - view.low) / factor))
  const low = Math.min(rate / 2 - span, Math.max(-rate / 2, around - span / 2))
  return { ...view, low, high: low + span }
}

/** The page of `lengthS` seconds that holds a sample, or everything for 0. */
export function timePage(view: View, rate: number, total: number, sample: number, lengthS: number): View {
  const length = Math.round(lengthS * rate)
  if (length <= 0 || length >= total) return { ...view, from: 0, to: total }
  const from = Math.floor(Math.min(sample, total - 1) / length) * length
  return { ...view, from, to: Math.min(total, from + length) }
}

/** FFT length that gives every column its own bin, where the samples allow. */
export function fftSize(rate: number, view: View): number {
  const want = (COLUMNS * rate) / (view.high - view.low)
  return Math.min(65536, Math.max(1024, 2 ** Math.ceil(Math.log2(want))))
}

/** Every line once, from coarse to fine, so that the whole picture shows early. */
export function lineOrder(lines: number): number[] {
  return [...new Set([8, 4, 2, 1].flatMap(step => Array.from({ length: Math.ceil(lines / step) }, (_, n) => n * step)))]
}

/** The samples one line is computed from: up to four frames from where the line starts. */
export function lineSamples(view: View, line: number, size: number, total: number): [number, number] {
  const step = (view.to - view.from) / LINES
  // At the end of the recording a line looks back, so its frame is full.
  const from = Math.max(0, Math.min(Math.floor(view.from + line * step), total - size))
  return [from, Math.min(total, from + Math.max(size, Math.min(4 * size, Math.ceil(step))))]
}

/** At most this many samples of each line are looked at for overload. */
const LOOKED = 65_536
/** The samples of a line that are looked at for overload, and whether that is all of them. */
export function overloadSamples(view: View, line: number, total: number): [from: number, to: number, all: boolean] {
  const step = (view.to - view.from) / LINES
  const from = Math.floor(view.from + line * step)
  const to = Math.min(total, Math.floor(view.from + (line + 1) * step))
  return [from, Math.min(to, from + LOOKED), to - from <= LOOKED]
}

/** Runs of marked lines, as `[first, after]`. */
export function runs(marked: readonly boolean[]): [number, number][] {
  const all: [number, number][] = []
  marked.forEach((on, line) => {
    const last = all.at(-1)
    if (!on) return
    if (last && last[1] === line) last[1] = line + 1
    else all.push([line, line + 1])
  })
  return all
}

/** Levels to colour between: just under the noise to a strong signal. */
export function levels(lines: Iterable<Float32Array>): [number, number] {
  const sample: number[] = []
  for (const line of lines) for (let i = 0; i < line.length; i += 7) if (line[i]! > -199) sample.push(line[i]!)
  if (sample.length === 0) return [-120, -60]
  sample.sort((a, b) => a - b)
  const middle = sample[Math.floor(sample.length / 2)]!
  return [middle - 5, Math.max(middle + 30, sample[Math.floor(sample.length * 0.999)]!)]
}

/** The passband of a receiver: one side of the dial for SSB, both for the rest. */
export function passband(r: Pick<Receiver, "dialHz" | "widthHz" | "mode">): [number, number] {
  if (r.mode === "usb") return [r.dialHz, r.dialHz + r.widthHz]
  if (r.mode === "lsb") return [r.dialHz - r.widthHz, r.dialHz]
  return [r.dialHz - r.widthHz / 2, r.dialHz + r.widthHz / 2]
}

export type Grip = "low" | "high" | "dial"
type Tuned = Pick<Receiver, "dialHz" | "widthHz" | "mode">

/** What the mouse takes hold of at `hz`: an edge of the passband, the receiver itself, or nothing. */
export function gripAt(r: Tuned, hz: number, nearHz: number): Grip | null {
  const [low, high] = passband(r)
  // Broadcast FM has one width, and the edge at the dial of a sideband is the dial.
  const edges: [Grip, number][] = r.mode === "wfm" ? [] : [["low", low], ["high", high]]
  const [edge] = edges.filter(([, at]) => at !== r.dialHz && Math.abs(hz - at) <= nearHz).sort((a, b) => Math.abs(hz - a[1]) - Math.abs(hz - b[1]))
  if (edge) return edge[0]
  return hz >= low - nearHz && hz <= high + nearHz ? "dial" : null
}

/** How far one step tunes: whole channels where there are channels, and fine for the rest. */
export const TUNE_STEP: Record<Mode, number> = { am: 1000, ams: 1000, fm: 1000, wfm: 100_000, usb: 10, lsb: 10, cw: 10 }
const MIN_WIDTH = 100

/** The receiver while it is dragged by `grip` from `fromHz` to `toHz`. */
export function dragged(r: Tuned, grip: Grip, fromHz: number, toHz: number): Pick<Receiver, "dialHz" | "widthHz"> {
  const { dialHz, widthHz } = r
  if (grip === "dial") {
    const step = r.mode === "wfm" ? TUNE_STEP.wfm : 10
    return { dialHz: Math.round((dialHz + toHz - fromHz) / step) * step, widthHz }
  }
  const out = grip === "high" ? toHz - fromHz : fromHz - toHz
  // One side moves alone for a sideband. The others stay even around the dial.
  const width = widthHz + (r.mode === "usb" || r.mode === "lsb" ? out : 2 * out)
  return { dialHz, widthHz: Math.max(MIN_WIDTH, Math.round(width / 50) * 50) }
}

/** The dial after a key, or null when the key does not tune. */
export function keyTuned(r: Tuned, key: string, fast: boolean): number | null {
  const by = { ArrowRight: 1, ArrowUp: 1, ArrowLeft: -1, ArrowDown: -1, PageUp: 10, PageDown: -10 }[key]
  if (!by) return null
  const step = TUNE_STEP[r.mode]
  // From between two steps, the first one goes to the next of them.
  const from = by > 0 ? Math.floor(r.dialHz / step) : Math.ceil(r.dialHz / step)
  return (from + by * (fast ? 10 : 1)) * step
}

/** Round, evenly spaced frequencies for the scale. */
export function ticks(lowHz: number, highHz: number, about = 8): number[] {
  const rough = (highHz - lowHz) / about
  const power = 10 ** Math.floor(Math.log10(rough))
  const step = [1, 2, 5, 10].map(m => m * power).find(s => s >= rough) ?? 10 * power
  const out: number[] = []
  for (let n = Math.ceil(lowHz / step); n * step <= highHz; n += 1) out.push(n * step)
  return out
}

/** Frequency in kHz to the hertz, without needless zeros. */
export const kHz = (hz: number) => (hz / 1000).toFixed(3).replace(/\.?0+$/, "")

/** Hertz from kHz as typed, or null. */
export function parseKHz(text: string): number | null {
  const v = Number(text.trim().replace(",", "."))
  return text.trim() !== "" && Number.isFinite(v) && v > 0 ? Math.round(v * 1000) : null
}

/** Time into the recording. */
export function elapsed(samples: number, rate: number): string {
  const s = Math.max(0, samples / rate)
  const m = Math.floor(s / 60)
  const rest = (s - m * 60).toFixed(1).padStart(4, "0")
  return m >= 60 ? `${Math.floor(m / 60)}:${String(m % 60).padStart(2, "0")}:${rest}` : `${m}:${rest}`
}

/** UTC of a sample when the recording says when it was made. */
export function utcAt(info: Info, sample: number): string | null {
  const s = segmentAt(info, sample)
  if (s.utcMs === null) return null
  return new Date(s.utcMs + ((sample - s.start) / info.rate) * 1000).toISOString().replace("T", " ").slice(0, 19) + "Z"
}

/** The recording among the files the operator chose: one WAV file or the two of SigMF, or what is missing. */
export function pairFiles<T extends { name: string }>(files: readonly T[]): { meta: T; data: T } | { wave: T } | { error: string } {
  if (files.length === 1 && /\.wav$/i.test(files[0]!.name)) return { wave: files[0]! }
  const meta = files.filter(f => f.name.endsWith(".sigmf-meta"))
  if (meta.length !== 1) return { error: meta.length === 0 ? "Select the .sigmf-meta file and its .sigmf-data file together, or one .wav file." : "Select the files of one recording only." }
  const base = meta[0]!.name.slice(0, -"meta".length)
  const data = files.find(f => f.name === `${base}data`)
  return data ? { meta: meta[0]!, data } : { error: `Choose ${base}data together with ${meta[0]!.name}.` }
}
