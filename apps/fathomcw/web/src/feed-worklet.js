// Plays audio that arrives on the port, for the Listen monitor when the desktop
// shell reads the card itself (there is no MediaStream to tap then).
//
// Blocks are mono Float32Arrays at `processorOptions.inputRate`. They are
// resampled to the context's rate by linear interpolation, which is plenty for
// a CW monitor that a narrow band-pass follows. A little audio is held back so
// the 20 ms blocks play without gaps; if the queue grows past a quarter second
// (the window was busy), it is cut back so Listen stays close to live.
export const FEED_HOLD_SEC = 0.06
export const FEED_MAX_SEC = 0.25

/** The queue and resampler, apart from the worklet so it can be tested. */
export class FeedQueue {
  constructor(inputRate, outputRate) {
    this.inputRate = inputRate > 0 ? inputRate : outputRate
    this.step = this.inputRate / outputRate
    this.ring = new Float32Array(Math.ceil(this.inputRate * 2))
    this.write = 0
    /** Samples held, oldest first. */
    this.size = 0
    /** Read position, in input samples from the oldest one held. */
    this.pos = 0
    this.playing = false
  }

  /** Input samples not yet played. */
  get queued() {
    return this.size - this.pos
  }

  push(block) {
    const ring = this.ring
    for (let n = 0; n < block.length; n += 1) {
      ring[this.write] = block[n]
      this.write = (this.write + 1) % ring.length
    }
    this.size = Math.min(ring.length, this.size + block.length)
    if (this.queued > FEED_MAX_SEC * this.inputRate) this.skipAhead()
  }

  /** Throw away what has played and everything older than the hold, then play on from there. */
  skipAhead() {
    const excess = Math.floor(this.queued - FEED_HOLD_SEC * this.inputRate)
    if (excess <= 0) return
    this.size -= Math.floor(this.pos) + excess
    this.pos -= Math.floor(this.pos)
  }

  at(index) {
    const ring = this.ring
    const start = (this.write - this.size + ring.length) % ring.length
    return ring[(start + index) % ring.length]
  }

  /** Fill `out` at the output rate. Silence while the hold refills. */
  fill(out) {
    if (!this.playing && this.queued >= FEED_HOLD_SEC * this.inputRate) this.playing = true
    for (let n = 0; n < out.length; n += 1) {
      const whole = Math.floor(this.pos)
      if (!this.playing || whole + 1 >= this.size) {
        out[n] = 0
        this.playing = false
        continue
      }
      const a = this.at(whole)
      const b = this.at(whole + 1)
      out[n] = a + (b - a) * (this.pos - whole)
      this.pos += this.step
    }
    // Forget what has been played.
    const played = Math.floor(this.pos)
    if (played > 0) {
      this.size -= played
      this.pos -= played
    }
  }
}

const Base = globalThis.AudioWorkletProcessor ?? class {}

class FathomFeed extends Base {
  constructor(options) {
    super()
    const inputRate = Number(options?.processorOptions?.inputRate)
    this.queue = new FeedQueue(inputRate, globalThis.sampleRate)
    this.port.onmessage = (event) => {
      if (event.data instanceof Float32Array) this.queue.push(event.data)
    }
  }

  process(_inputs, outputs) {
    const out = outputs[0]?.[0]
    if (out) this.queue.fill(out)
    return true
  }
}

if (typeof globalThis.registerProcessor === "function") globalThis.registerProcessor("fathom-feed", FathomFeed)
