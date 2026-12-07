// Listening AGC for CW that does not pump.
//
// A plain compressor lets the gain climb in every gap between dits, so the
// noise swells between elements and the signal "breathes". This one:
// - looks a few milliseconds ahead, so the first dit of a loud station is
//   already turned down when it reaches the ear (no thump, no overshoot);
// - holds the level through character and word gaps (hang), so the noise
//   floor stays put while a station sends;
// - only then lets the gain rise, slowly, to find the next, weaker signal;
// - never boosts more than MAX_GAIN, so an empty band stays quiet.
// It runs after the Listen filter, so a loud neighbour outside the filter
// cannot pull the station down.

export const AGC_TARGET = 0.25
export const AGC_LOOKAHEAD_SEC = 0.005
export const AGC_HANG_SEC = 1.0
/** Any peak within 6 dB of the held level restarts the hang. */
export const AGC_HANG_REFRESH = 0.5
export const AGC_DECAY_DB_PER_SEC = 20
export const AGC_MAX_GAIN = 1000

export class CwAgc {
  constructor(sampleRate) {
    this.rate = sampleRate
    this.delay = new Float32Array(Math.max(1, Math.round(sampleRate * AGC_LOOKAHEAD_SEC)))
    this.at = 0
    // Peak of the samples now in the delay line, kept as a monotone queue
    // in two rings (no allocation on the audio thread).
    const size = this.delay.length + 2
    this.qAt = new Float64Array(size)
    this.qMag = new Float32Array(size)
    this.head = 0
    this.tail = 0
    this.n = 0
    this.level = AGC_TARGET / AGC_MAX_GAIN
    this.held = 0
    this.logGain = Math.log(AGC_MAX_GAIN)
    this.decay = Math.pow(10, -AGC_DECAY_DB_PER_SEC / 20 / sampleRate)
    this.hangSamples = Math.round(sampleRate * AGC_HANG_SEC)
    // Gain smoothing, in log terms so a 60 dB drop lands inside the
    // look-ahead as surely as a 6 dB one.
    this.smooth = 1 - Math.exp(-1 / (sampleRate * AGC_LOOKAHEAD_SEC * 0.2))
    this.enabled = true
  }

  /**
   * Forget the last station (after a hop), so a weak one is heard at once
   * instead of after the hang and the slow climb. The look-ahead still
   * catches a loud one.
   */
  reset() {
    this.level = AGC_TARGET / AGC_MAX_GAIN
    this.held = 0
    this.logGain = Math.log(AGC_MAX_GAIN)
  }

  /** Processes `input` into `output` (may be the same array). */
  run(input, output) {
    const span = this.delay.length
    const floor = AGC_TARGET / AGC_MAX_GAIN
    for (let k = 0; k < input.length; k += 1) {
      const x = input[k]
      const mag = Math.abs(x)
      const n = this.n
      // Sliding maximum over the look-ahead window.
      const size = this.qAt.length
      while (this.tail !== this.head) {
        const last = (this.tail + size - 1) % size
        if (this.qMag[last] > mag) break
        this.tail = last
      }
      this.qAt[this.tail] = n
      this.qMag[this.tail] = mag
      this.tail = (this.tail + 1) % size
      if (this.qAt[this.head] <= n - span) this.head = (this.head + 1) % size
      const ahead = this.qMag[this.head]
      if (ahead >= this.level) {
        this.level = ahead
        this.held = this.hangSamples
      } else if (ahead >= this.level * AGC_HANG_REFRESH) {
        // The station is still sending at about this level: keep holding.
        this.held = this.hangSamples
      } else if (this.held > 0) {
        this.held -= 1
      } else {
        this.level = Math.max(this.level * this.decay, floor, ahead)
      }
      const want = Math.log(AGC_TARGET / Math.max(this.level, floor))
      // Turning down is quick (within the look-ahead); turning up follows the
      // slow level decay, so the smoother only removes zipper noise.
      this.logGain += (want - this.logGain) * this.smooth
      const gain = Math.exp(this.logGain)
      const out = this.delay[this.at]
      this.delay[this.at] = x
      this.at = (this.at + 1) % span
      output[k] = this.enabled ? out * gain : out
      this.n = n + 1
    }
  }
}

const Base = globalThis.AudioWorkletProcessor ?? class {}

class FathomAgc extends Base {
  constructor() {
    super()
    this.agc = new CwAgc(globalThis.sampleRate ?? 48000)
    this.port.onmessage = (event) => {
      if (event.data && typeof event.data.enabled === "boolean") this.agc.enabled = event.data.enabled
      if (event.data && event.data.reset) this.agc.reset()
    }
  }

  process(inputs, outputs) {
    const input = inputs[0] && inputs[0][0]
    const output = outputs[0] && outputs[0][0]
    if (!output) return true
    if (!input) {
      output.fill(0)
      this.agc.run(output, output)
      return true
    }
    this.agc.run(input, output)
    return true
  }
}

if (typeof globalThis.registerProcessor === "function") globalThis.registerProcessor("fathom-agc", FathomAgc)

/** Current gain, for tests. */
export function agcGain(agc) {
  return Math.exp(agc.logGain)
}
