const POST_SAMPLES = 2048

// Audio goes to every port the UI hands us (the waterfall and decode workers),
// so the UI thread never has to relay samples.
class FathomMic extends AudioWorkletProcessor {
  constructor() {
    super()
    this.pending = new Float32Array(POST_SAMPLES)
    this.used = 0
    this.targets = []
    this.port.onmessage = (event) => {
      if (event.data && event.data.kind === "target" && event.data.port) this.targets.push(event.data.port)
    }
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
        const full = this.pending
        for (const target of this.targets) {
          const copy = full.slice()
          target.postMessage(copy, [copy.buffer])
        }
        this.pending = new Float32Array(POST_SAMPLES)
        this.used = 0
      }
    }
    return true
  }
}

registerProcessor("fathom-mic", FathomMic)
