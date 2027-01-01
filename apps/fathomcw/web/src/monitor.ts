// Listen to one station: the live input through two band-pass stages centerd on
// the station's audio offset, so a crowded band sounds like a single signal.

import { SLICE_DEFAULT_HZ, clampSliceWidth } from "./listen-slice.ts"

/** Filter widths offered in the tuned-station pane. 0 means the whole passband. */
export const MONITOR_WIDTHS = [100, 250, 500, 0] as const

export const MONITOR_KEY = "fathom.monitor"

/** Narrowest and widest Listen filter that drag, wheel and Ctrl+Up/Down reach. */
export const MIN_LISTEN_HZ = 20
export const MAX_LISTEN_HZ = 700

/** Wheel and Ctrl+Up/Down steps: fine where it matters, coarse at the wide end. */
export const LISTEN_STEPS = [20, 30, 40, 50, 60, 80, 100, 120, 150, 200, 250, 300, 400, 500, 600, 700] as const

/** A width from anywhere (drag, saved settings): 0 is Wide, otherwise whole Hz in range. */
export function clampWidth(widthHz: number): number {
  if (!Number.isFinite(widthHz) || widthHz <= 0) return 0
  return Math.round(Math.min(Math.max(widthHz, MIN_LISTEN_HZ), MAX_LISTEN_HZ))
}

/** One step wider (+1) or narrower (-1). Narrowing Wide lands on the widest filter. */
export function stepWidth(widthHz: number, direction: 1 | -1): number {
  const width = clampWidth(widthHz)
  if (width === 0) return direction < 0 ? MAX_LISTEN_HZ : 0
  if (direction > 0) return LISTEN_STEPS.find((step) => step > width) ?? MAX_LISTEN_HZ
  return [...LISTEN_STEPS].reverse().find((step) => step < width) ?? MIN_LISTEN_HZ
}

/** Dragging a passband edge: the filter stays centerd on the station, so the width is twice the distance. */
export function widthFromEdge(centerHz: number, edgeHz: number): number {
  return clampWidth(Math.max(2 * Math.abs(edgeHz - centerHz), MIN_LISTEN_HZ))
}

/** `agc`: level the station with the listening AGC (see agc-worklet.js). */
/** `sliceWidthHz` is the I/Q slice's width; `widthHz` the receiver-audio filter's. */
export type MonitorPrefs = { widthHz: number; volume: number; agc: boolean; sliceWidthHz: number }

export const DEFAULT_MONITOR: MonitorPrefs = { widthHz: 250, volume: 0.5, agc: true, sliceWidthHz: SLICE_DEFAULT_HZ }

export function readMonitor(raw: string | null): MonitorPrefs {
  if (!raw) return { ...DEFAULT_MONITOR }
  try {
    const parsed = JSON.parse(raw) as Partial<MonitorPrefs>
    const saved = parsed.widthHz
    const widthHz =
      typeof saved === "number" && (saved === 0 || (saved >= MIN_LISTEN_HZ && saved <= MAX_LISTEN_HZ)) ? clampWidth(saved) : DEFAULT_MONITOR.widthHz
    const volume =
      typeof parsed.volume === "number" && parsed.volume >= 0 && parsed.volume <= 1 ? parsed.volume : DEFAULT_MONITOR.volume
    const agc = typeof parsed.agc === "boolean" ? parsed.agc : DEFAULT_MONITOR.agc
    const sliceWidthHz = typeof parsed.sliceWidthHz === "number" ? clampSliceWidth(parsed.sliceWidthHz) : DEFAULT_MONITOR.sliceWidthHz
    return { widthHz, volume, agc, sliceWidthHz }
  } catch {
    return { ...DEFAULT_MONITOR }
  }
}

export function writeMonitor(prefs: MonitorPrefs): string {
  return JSON.stringify({ widthHz: prefs.widthHz, volume: prefs.volume, agc: prefs.agc, sliceWidthHz: prefs.sliceWidthHz })
}

export type MonitorFilter = {
  type: BiquadFilterType
  frequency: number
  Q: number
}

/**
 * Fourth-order Butterworth low-pass poles (angles from the positive real
 * axis). Each becomes one band-pass resonator, so the station is flat across
 * the width and a neighbour 1.2 widths away is about 30 dB down. Identical
 * stages in a row cannot do that: their skirts stay soft.
 */
const BUTTERWORTH_4 = [112.5, 157.5, 202.5, 247.5].map((deg) => (deg * Math.PI) / 180)

/** Where to listen, in real audio. IQ offsets are signed; odd values fall back to 600 Hz. */
export function monitorCenter(centerHz: number, sampleRate: number): number {
  return Math.min(Math.max(Number.isFinite(centerHz) ? Math.abs(centerHz) : 600, 100), sampleRate / 2 - 100)
}

export function monitorStages(centerHz: number, widthHz: number, sampleRate: number): MonitorFilter[] {
  const nyquist = sampleRate / 2
  const center = monitorCenter(centerHz, sampleRate)
  if (!(widthHz > 0)) return BUTTERWORTH_4.map(() => ({ type: "allpass" as BiquadFilterType, frequency: center, Q: 0.0001 }))
  // Edges sit width/2 either side of the station; the transform's center is
  // their geometric mean.
  const low = Math.max(center - Math.max(widthHz, 20) / 2, 30)
  const high = Math.min(center + Math.max(widthHz, 20) / 2, nyquist - 30)
  const w0 = 2 * Math.PI * Math.sqrt(low * high)
  const bw = 2 * Math.PI * (high - low)
  return BUTTERWORTH_4.map((angle) => {
    // Low-pass pole p, band-pass poles solve s^2 - p*B*s + w0^2 = 0. Keep the
    // root in the upper half plane; its conjugate comes with the biquad.
    const pr = Math.cos(angle) * bw
    const pi = Math.sin(angle) * bw
    // disc = (pB)^2 - 4 w0^2
    const dr = pr * pr - pi * pi - 4 * w0 * w0
    const di = 2 * pr * pi
    const mag = Math.hypot(dr, di)
    let sr = Math.sqrt((mag + dr) / 2)
    let si = Math.sign(di || 1) * Math.sqrt(Math.max(mag - dr, 0) / 2)
    // Pick the root with positive imaginary part.
    let rr = (pr + sr) / 2
    let ri = (pi + si) / 2
    if (ri < 0) {
      sr = -sr
      si = -si
      rr = (pr + sr) / 2
      ri = (pi + si) / 2
    }
    const natural = Math.hypot(rr, ri)
    const frequency = Math.min(natural / (2 * Math.PI), nyquist - 20)
    return { type: "bandpass" as BiquadFilterType, frequency, Q: Math.min(natural / (2 * Math.max(-rr, 1e-6)), 500) }
  })
}

/** |H| of one Web Audio band-pass stage (RBJ, 0 dB peak) at `hz`. */
export function stageGain(stage: MonitorFilter, hz: number, sampleRate: number): number {
  if (stage.type !== "bandpass") return 1
  const w0 = (2 * Math.PI * stage.frequency) / sampleRate
  const alpha = Math.sin(w0) / (2 * stage.Q)
  const w = (2 * Math.PI * hz) / sampleRate
  const c1 = Math.cos(w)
  const s1 = Math.sin(w)
  const c2 = Math.cos(2 * w)
  const s2 = Math.sin(2 * w)
  const num = Math.hypot(alpha - alpha * c2, alpha * s2)
  const a1 = -2 * Math.cos(w0)
  const a2 = 1 - alpha
  const den = Math.hypot(1 + alpha + a1 * c1 + a2 * c2, a1 * s1 + a2 * s2)
  return num / den
}

export function chainGain(stages: MonitorFilter[], hz: number, sampleRate: number): number {
  return stages.reduce((gain, stage) => gain * stageGain(stage, hz, sampleRate), 1)
}

/** Listening gain from a 0..1 slider. Squared so the low end is usable. */
export function monitorGain(on: boolean, volume: number): number {
  if (!on) return 0
  const v = Math.min(Math.max(volume, 0), 1)
  return v * v * 4
}

/** A center move larger than this is a hop to another station. */
const HOP_HZ = 40

const agcModules = new WeakMap<BaseAudioContext, Promise<void>>()

/** Loads the AGC worklet once per context. */
function loadAgc(context: BaseAudioContext): Promise<void> {
  let loading = agcModules.get(context)
  if (!loading) {
    loading = context.audioWorklet.addModule(new URL("./agc-worklet.js", import.meta.url))
    agcModules.set(context, loading)
  }
  return loading
}

/** Final gain: the AGC already brings the station to a fixed level. */
export function monitorLevel(on: boolean, volume: number, agc: boolean, makeup: number): number {
  return monitorGain(on, volume) * (agc ? 1 : makeup)
}

export class AudioMonitor {
  private readonly context: AudioContext
  private readonly stages: BiquadFilterNode[]
  private readonly gain: GainNode
  private center = 600
  private width = 250
  /** Brings the passband back to unity after the staggered stages. */
  private makeup = 1
  private on = false
  private volume = 0
  private agcWanted = true
  /** The AGC between the filter and the volume, once its worklet has loaded. */
  private agc: AudioWorkletNode | null = null
  private disposed = false

  constructor(context: AudioContext, source: AudioNode) {
    this.context = context
    this.stages = BUTTERWORTH_4.map(() => context.createBiquadFilter())
    this.gain = context.createGain()
    this.gain.gain.value = 0
    let tail: AudioNode = source
    for (const stage of this.stages) {
      tail.connect(stage)
      tail = stage
    }
    tail.connect(this.gain)
    this.gain.connect(context.destination)
    this.apply(true)
    void this.insertAgc(tail)
  }

  /** Puts the AGC between the last filter stage and the volume. Without it, Listen still works, unlevelled. */
  private async insertAgc(tail: AudioNode) {
    try {
      await loadAgc(this.context)
    } catch {
      return
    }
    if (this.disposed) return
    const agc = new AudioWorkletNode(this.context, "fathom-agc", {
      channelCount: 1,
      channelCountMode: "explicit",
      outputChannelCount: [1],
    })
    agc.port.postMessage({ enabled: this.agcWanted })
    tail.disconnect(this.gain)
    tail.connect(agc)
    agc.connect(this.gain)
    this.agc = agc
    this.level()
  }

  set(center: number, width: number, on: boolean, volume: number, agc = true) {
    const moved = center !== this.center || width !== this.width
    // Following a drifting station moves the center a few Hz: same station.
    const hopped = Math.abs(center - this.center) > HOP_HZ
    this.center = center
    this.width = width
    this.on = on
    this.volume = volume
    if (moved) this.apply(false)
    // A new station: start levelling afresh rather than from the old one.
    if (hopped) this.agc?.port.postMessage({ reset: true })
    if (agc !== this.agcWanted) {
      this.agcWanted = agc
      this.agc?.port.postMessage({ enabled: agc })
    }
    this.level()
  }

  /** Start levelling afresh, for a new station at the same pitch (the I/Q slice). */
  restartLevel() {
    this.agc?.port.postMessage({ reset: true })
  }

  /** Whether the AGC is in the chain and on. */
  get levelling(): boolean {
    return this.agc !== null && this.agcWanted
  }

  private level() {
    // A short ramp, so switching on or hopping stations does not click.
    this.gain.gain.setTargetAtTime(
      monitorLevel(this.on, this.volume, this.levelling, this.makeup),
      this.context.currentTime,
      0.02,
    )
  }

  dispose() {
    this.disposed = true
    this.gain.disconnect()
    this.agc?.disconnect()
    for (const stage of this.stages) stage.disconnect()
  }

  private apply(now: boolean) {
    const filters = monitorStages(this.center, this.width, this.context.sampleRate)
    const rate = this.context.sampleRate
    const peak = chainGain(filters, monitorCenter(this.center, rate), rate)
    this.makeup = peak > 1e-6 ? Math.min(1 / peak, 1000) : 1
    this.stages.forEach((stage, index) => {
      const filter = filters[index]
      stage.type = filter.type
      if (now) {
        stage.frequency.value = filter.frequency
        stage.Q.value = filter.Q
      } else {
        stage.frequency.setTargetAtTime(filter.frequency, this.context.currentTime, 0.015)
        stage.Q.setTargetAtTime(filter.Q, this.context.currentTime, 0.015)
      }
    })
  }
}
