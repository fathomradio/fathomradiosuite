const POST_SAMPLES = 2048

class FathomMic extends AudioWorkletProcessor {
  constructor() {
    super()
    this.pending = new Float32Array(POST_SAMPLES)
    this.used = 0
  }

  process(inputs) {
    const channel = inputs[0] && inputs[0][0]
    if (!channel || !channel.length) return true
    let offset = 0
    while (offset < channel.length) {
      const space = this.pending.length - this.used
      const count = Math.min(space, channel.length - offset)
      this.pending.set(channel.subarray(offset, offset + count), this.used)
      this.used += count
      offset += count
      if (this.used === this.pending.length) {
        const copy = this.pending.slice()
        this.port.postMessage(copy, [copy.buffer])
        this.pending = new Float32Array(POST_SAMPLES)
        this.used = 0
      }
    }
    return true
  }
}

registerProcessor("fathom-mic", FathomMic)
