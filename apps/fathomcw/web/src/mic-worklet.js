const POST_SAMPLES = 2048

// Audio goes to every port the UI hands us (the waterfall and decode workers,
// and the recorder), so the UI thread never has to relay samples.
//
// With `processorOptions.stereo` the posts are interleaved I/Q frames
// [i0, q0, i1, q1, ...] from the left and right channels of an SDR sound card.
class FathomMic extends AudioWorkletProcessor {
  constructor(options) {
    super()
    this.stereo = Boolean(options && options.processorOptions && options.processorOptions.stereo)
    this.pending = new Float32Array(POST_SAMPLES * (this.stereo ? 2 : 1))
    this.used = 0
    this.targets = []
    this.warnedMono = false
    this.port.onmessage = (event) => {
      if (event.data && event.data.kind === "target" && event.data.port) this.targets.push(event.data.port)
    }
  }

  process(inputs) {
    const input = inputs[0]
    const left = input && input[0]
    if (!left || !left.length) return true
    if (!this.stereo) {
      this.take(left)
      return true
    }
    const right = input[1]
    if (!right && !this.warnedMono) {
      // The card gave one channel: there is no Q to pair with I.
      this.warnedMono = true
      this.port.postMessage({ kind: "mono" })
    }
    const frames = new Float32Array(left.length * 2)
    for (let n = 0; n < left.length; n += 1) {
      frames[2 * n] = left[n]
      frames[2 * n + 1] = right ? right[n] : 0
    }
    this.take(frames)
    return true
  }

  take(channel) {
    let offset = 0
    while (offset < channel.length) {
      const space = this.pending.length - this.used
      const count = Math.min(space, channel.length - offset)
      this.pending.set(channel.subarray(offset, offset + count), this.used)
      this.used += count
      offset += count
      if (this.used === this.pending.length) {
        const full = this.pending
        for (const target of this.targets) {
          const copy = full.slice()
          target.postMessage(copy, [copy.buffer])
        }
        this.pending = new Float32Array(full.length)
        this.used = 0
      }
    }
  }
}

registerProcessor("fathom-mic", FathomMic)
