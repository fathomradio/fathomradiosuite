// Listen: one slice of the band, heard as a CW tone at the pitch.
//
// The slice is moved down to 0 Hz, the rate is cut to about 24 kHz with a
// short low-pass, a complex low-pass keeps only the slice, and the result is
// moved up to the pitch. Keeping both I and Q until the last step means a
// station on the other side of the slice is not heard at the same pitch.
// Receiver audio goes in as I with Q at zero: its mirror image sits at minus
// the slice's frequency and is filtered out, as long as the slice is further
// from 0 Hz than half its width (receiver audio slices are well above that).
// Work is done only for blocks that are pushed, so a stopped slice costs nothing.

/** Narrowest and widest slice the slider and edges reach, in Hz. */
export const SLICE_MIN_HZ = 50
export const SLICE_MAX_HZ = 3000
export const SLICE_DEFAULT_HZ = 500

/** Rate after decimation; the slice and the pitch fit well inside it. */
const TARGET_RATE = 24000
/** Removes the centre line (DC) before mixing, so it is not heard near 0 Hz. */
const DC_CORNER_HZ = 10
/** Fourth-order Butterworth low-pass as two biquads. */
const BUTTERWORTH_Q = [0.5411961, 1.3065630]

/** A slice width from anywhere (slider, drag, saved settings), in range and whole Hz. */
export function clampSliceWidth(widthHz: number): number {
  if (!Number.isFinite(widthHz)) return SLICE_DEFAULT_HZ
  return Math.round(Math.min(Math.max(widthHz, SLICE_MIN_HZ), SLICE_MAX_HZ))
}

/** One step wider (+1) or narrower (-1) for the wheel and Ctrl+Up/Down: about 15%, on 10 Hz. */
export function stepSliceWidth(widthHz: number, direction: 1 | -1): number {
  const width = clampSliceWidth(widthHz)
  const next = Math.round((direction > 0 ? width * 1.15 : width / 1.15) / 10) * 10
  return clampSliceWidth(next === width ? width + direction * 10 : next)
}

/** Whole-number decimation from `inputRate` to about 24 kHz. */
export function sliceDecimation(inputRate: number): number {
  return Math.max(1, Math.round(inputRate / TARGET_RATE))
}

/** Windowed-sinc low-pass taps for the decimator, normalised to unit gain at 0 Hz. */
export function decimatorTaps(inputRate: number, factor: number): Float64Array {
  if (factor <= 1) return Float64Array.of(1)
  const outRate = inputRate / factor
  // Passband to half the widest slice, stopband from where that would alias back.
  const transition = Math.max(outRate - SLICE_MAX_HZ, outRate / 4)
  let count = Math.ceil((5.5 * inputRate) / transition)
  if (count % 2 === 0) count += 1
  const cutoff = outRate / 2 / inputRate
  const middle = (count - 1) / 2
  const taps = new Float64Array(count)
  let sum = 0
  for (let n = 0; n < count; n += 1) {
    const t = n - middle
    const sinc = t === 0 ? 2 * cutoff : Math.sin(2 * Math.PI * cutoff * t) / (Math.PI * t)
    // Blackman window: about 74 dB down outside the transition.
    const w = 0.42 - 0.5 * Math.cos((2 * Math.PI * n) / (count - 1)) + 0.08 * Math.cos((4 * Math.PI * n) / (count - 1))
    taps[n] = sinc * w
    sum += taps[n]
  }
  for (let n = 0; n < count; n += 1) taps[n] /= sum
  return taps
}

type Biquad = { b0: number; b1: number; b2: number; a1: number; a2: number }

function lowPass(cutoffHz: number, rate: number, q: number): Biquad {
  const w = (2 * Math.PI * Math.min(cutoffHz, rate * 0.45)) / rate
  const alpha = Math.sin(w) / (2 * q)
  const cos = Math.cos(w)
  const a0 = 1 + alpha
  const b = (1 - cos) / 2 / a0
  return { b0: b, b1: 2 * b, b2: b, a1: (-2 * cos) / a0, a2: (1 - alpha) / a0 }
}

export class ListenSlice {
  readonly inputRate: number
  /** 2 for interleaved I/Q frames, 1 for receiver audio. */
  readonly channels: 1 | 2
  readonly factor: number
  /** Rate of the audio `push` returns. */
  readonly outputRate: number
  private readonly taps: Float64Array
  /** Mixed I and Q, each written twice so the filter reads one straight run. */
  private readonly histI: Float64Array
  private readonly histQ: Float64Array
  private write = 0
  private mixCos = 1
  private mixSin = 0
  private offsetHz = 0
  private widthHz = SLICE_DEFAULT_HZ
  private pitchHz = 600
  private swap = false
  private stage: Biquad[] = []
  /** Biquad state per stage: I then Q, two values each. */
  private readonly state = new Float64Array(BUTTERWORTH_Q.length * 4)
  private toneCos = 1
  private toneSin = 0
  private toneStepCos = 1
  private toneStepSin = 0
  private dcI = 0
  private dcQ = 0
  private lastI = 0
  private lastQ = 0
  private readonly dcPole: number

  constructor(inputRate: number, channels: 1 | 2 = 2) {
    this.inputRate = inputRate > 0 ? inputRate : TARGET_RATE
    this.channels = channels
    this.factor = sliceDecimation(this.inputRate)
    this.outputRate = this.inputRate / this.factor
    this.taps = decimatorTaps(this.inputRate, this.factor)
    this.histI = new Float64Array(this.taps.length * 2)
    this.histQ = new Float64Array(this.taps.length * 2)
    this.dcPole = 1 - (2 * Math.PI * DC_CORNER_HZ) / this.inputRate
    this.configure()
  }

  /** Where the slice is (Hz in the audio, signed on I/Q), how wide, the tone it plays at, and whether I and Q are swapped. */
  set(offsetHz: number, widthHz: number, pitchHz: number, swap: boolean) {
    const width = clampSliceWidth(widthHz)
    const pitch = Number.isFinite(pitchHz) && pitchHz > 0 ? pitchHz : 600
    const changed = width !== this.widthHz || pitch !== this.pitchHz
    this.offsetHz = Number.isFinite(offsetHz) ? offsetHz : 0
    this.widthHz = width
    this.pitchHz = pitch
    this.swap = swap
    if (changed) this.configure()
  }

  private configure() {
    this.stage = BUTTERWORTH_Q.map((q) => lowPass(this.widthHz / 2, this.outputRate, q))
    const step = (2 * Math.PI * this.pitchHz) / this.outputRate
    this.toneStepCos = Math.cos(step)
    this.toneStepSin = Math.sin(step)
  }

  /** Frames at the input rate in (interleaved I/Q, or receiver audio); the slice as mono audio at `outputRate` out. */
  push(frames: Float32Array): Float32Array {
    const real = this.channels === 1
    const pairs = real ? frames.length : frames.length >> 1
    const out = new Float32Array(Math.ceil(pairs / this.factor) + 1)
    let produced = 0
    const taps = this.taps
    const count = taps.length
    const histI = this.histI
    const histQ = this.histQ
    // The mixer oscillator turns by -2 pi offset / rate each sample.
    const angle = (-2 * Math.PI * this.offsetHz) / this.inputRate
    const stepCos = Math.cos(angle)
    const stepSin = Math.sin(angle)
    let c = this.mixCos
    let s = this.mixSin
    let dcI = this.dcI
    let dcQ = this.dcQ
    let lastI = this.lastI
    let lastQ = this.lastQ
    const pole = this.dcPole
    const iAt = this.swap ? 1 : 0
    const qAt = this.swap ? 0 : 1
    for (let n = 0; n < pairs; n += 1) {
      const rawI = real ? frames[n] : frames[2 * n + iAt]
      const rawQ = real ? 0 : frames[2 * n + qAt]
      dcI = rawI - lastI + pole * dcI
      dcQ = rawQ - lastQ + pole * dcQ
      lastI = rawI
      lastQ = rawQ
      // (I + jQ) times the oscillator, which moves the slice to 0 Hz.
      const mixedI = dcI * c - dcQ * s
      const mixedQ = dcI * s + dcQ * c
      const nextC = c * stepCos - s * stepSin
      s = s * stepCos + c * stepSin
      c = nextC
      const at = this.write % count
      histI[at] = mixedI
      histI[at + count] = mixedI
      histQ[at] = mixedQ
      histQ[at + count] = mixedQ
      this.write += 1
      if (this.write % this.factor !== 0) continue
      // The taps are symmetric, so the run after the newest sample can be read in either order.
      const from = at + 1
      let sumI = 0
      let sumQ = 0
      for (let k = 0; k < count; k += 1) {
        sumI += taps[k] * histI[from + k]
        sumQ += taps[k] * histQ[from + k]
      }
      out[produced] = this.channel(sumI, sumQ)
      produced += 1
    }
    // Keep the oscillator on the unit circle; once a block is plenty.
    const norm = 1.5 - 0.5 * (c * c + s * s)
    this.mixCos = c * norm
    this.mixSin = s * norm
    if (this.write >= count * this.factor * 1e6) this.write %= count * this.factor
    this.dcI = dcI
    this.dcQ = dcQ
    this.lastI = lastI
    this.lastQ = lastQ
    return out.subarray(0, produced)
  }

  /** Complex low-pass to the slice width, then up to the pitch; the real part is the audio. */
  private channel(i: number, q: number): number {
    const state = this.state
    let x = i
    let y = q
    for (let k = 0; k < this.stage.length; k += 1) {
      const f = this.stage[k]
      const s = k * 4
      const yi = f.b0 * x + state[s]
      state[s] = f.b1 * x - f.a1 * yi + state[s + 1]
      state[s + 1] = f.b2 * x - f.a2 * yi
      const yq = f.b0 * y + state[s + 2]
      state[s + 2] = f.b1 * y - f.a1 * yq + state[s + 3]
      state[s + 3] = f.b2 * y - f.a2 * yq
      x = yi
      y = yq
    }
    const cos = this.toneCos
    const sin = this.toneSin
    // A real input keeps half its level at positive frequencies: double it back.
    const sample = (x * cos - y * sin) * (this.channels === 1 ? 2 : 1)
    // Step the pitch oscillator, and keep it on the unit circle.
    let nextCos = cos * this.toneStepCos - sin * this.toneStepSin
    let nextSin = sin * this.toneStepCos + cos * this.toneStepSin
    const norm = 1.5 - 0.5 * (nextCos * nextCos + nextSin * nextSin)
    nextCos *= norm
    nextSin *= norm
    this.toneCos = nextCos
    this.toneSin = nextSin
    return sample
  }
}
