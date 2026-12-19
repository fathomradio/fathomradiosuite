// Play back a recording that was copied offline, with a playhead on the
// waterfall. Audio plays as recorded; Listen narrows it to the followed
// station with the same filter as live. I/Q recordings are turned into audio
// by a Weaver demodulator built from Web Audio nodes: the followed station is
// shifted to 0 Hz, low-passed on both arms (which removes the mirror image),
// and shifted back up to a 600 Hz tone.

import { AudioMonitor } from "./monitor.ts"
import type { TimedChar } from "./types"

export type Recording = {
  /** Mono samples, or interleaved I/Q pairs when `iq`. */
  samples: Float32Array
  sampleRate: number
  iq: boolean
}

/** Where an I/Q station is heard, Hz. */
export const IQ_TONE_HZ = 600
/** Each Weaver arm passes ±this around the station, so nothing folds over. */
export const IQ_HALF_WIDTH_HZ = 550

export function recordingFrames(recording: Recording): number {
  return Math.floor(recording.samples.length / (recording.iq ? 2 : 1))
}

export function recordingSeconds(recording: Recording): number {
  return recordingFrames(recording) / Math.max(1, recording.sampleRate)
}

export function clampSeconds(seconds: number, length: number): number {
  if (!Number.isFinite(seconds)) return 0
  return Math.min(Math.max(seconds, 0), Math.max(0, length))
}

/**
 * How much of a channel's copy has been played by `seconds`: the length of
 * the prefix of `shown` (which may be the tail of the full copy) heard so
 * far. Without timed characters everything counts as played.
 */
export function playedLength(chars: TimedChar[] | undefined, fullLength: number, shown: string, seconds: number): number {
  if (!chars || chars.length === 0) return shown.length
  let total = 0
  let heard = 0
  for (const timed of chars) {
    total += timed.ch.length
    if (timed.timeSec <= seconds) heard = total
  }
  if (total !== fullLength) return shown.length
  const cut = fullLength - shown.length
  return Math.min(shown.length, Math.max(0, heard - cut))
}

export type Graph = { input: AudioNode; output: AudioNode; dispose: () => void; tune: (offsetHz: number) => void }

export class RecordingPlayer {
  readonly recording: Recording
  readonly seconds: number
  private context: AudioContext | null = null
  private buffer: AudioBuffer | null = null
  private source: AudioBufferSourceNode | null = null
  private graph: Graph | null = null
  private monitor: AudioMonitor | null = null
  private startedAt = 0
  private offset = 0
  private token = 0
  private listen = { offsetHz: null as number | null, widthHz: 250, on: false, volume: 0.5, agc: true }
  private ended: (() => void) | null = null

  constructor(recording: Recording) {
    this.recording = recording
    this.seconds = recordingSeconds(recording)
  }

  /** Calls `listener` when playback reaches the end. Returns a function that stops the calls. */
  onEnd(listener: () => void): () => void {
    this.ended = listener
    return () => {
      if (this.ended === listener) this.ended = null
    }
  }

  get playing(): boolean {
    return this.source !== null
  }

  position(): number {
    if (!this.source || !this.context) return this.offset
    return clampSeconds(this.offset + (this.context.currentTime - this.startedAt), this.seconds)
  }

  async play(from = this.offset): Promise<void> {
    const context = this.ensure()
    await context.resume()
    this.stopSource()
    const at = clampSeconds(from >= this.seconds - 0.05 ? 0 : from, this.seconds)
    const source = context.createBufferSource()
    source.buffer = this.buffer
    source.connect(this.graph!.input)
    const token = ++this.token
    source.onended = () => {
      if (token !== this.token) return
      this.source = null
      this.offset = this.seconds
      this.ended?.()
    }
    this.offset = at
    this.startedAt = context.currentTime
    source.start(0, at)
    this.source = source
  }

  pause() {
    this.offset = this.position()
    this.stopSource()
  }

  seek(seconds: number) {
    const at = clampSeconds(seconds, this.seconds)
    if (this.source) void this.play(at)
    else this.offset = at
  }

  /** The followed station (audio offset, signed for I/Q) and the Listen controls. */
  setListen(offsetHz: number | null, widthHz: number, on: boolean, volume: number, agc = true) {
    this.listen = { offsetHz, widthHz, on, volume, agc }
    this.applyListen()
  }

  dispose() {
    this.stopSource()
    this.monitor?.dispose()
    this.graph?.dispose()
    void this.context?.close()
    this.context = null
  }

  private stopSource() {
    const source = this.source
    this.source = null
    this.token += 1
    if (!source) return
    source.onended = null
    try {
      source.stop()
    } catch {
      // Already stopped.
    }
    source.disconnect()
  }

  private ensure(): AudioContext {
    if (this.context) return this.context
    const context = new AudioContext()
    const { recording } = this
    const frames = Math.max(1, recordingFrames(recording))
    const rate = Math.min(Math.max(recording.sampleRate, 3000), 768_000)
    const buffer = context.createBuffer(recording.iq ? 2 : 1, frames, rate)
    if (recording.iq) {
      const i = buffer.getChannelData(0)
      const q = buffer.getChannelData(1)
      for (let n = 0; n < frames; n += 1) {
        i[n] = recording.samples[2 * n]
        q[n] = recording.samples[2 * n + 1]
      }
    } else {
      buffer.getChannelData(0).set(recording.samples.subarray(0, frames))
    }
    this.context = context
    this.buffer = buffer
    this.graph = recording.iq ? weaver(context) : passThrough(context)
    this.monitor = new AudioMonitor(context, this.graph.output)
    this.applyListen()
    return context
  }

  private applyListen() {
    if (!this.monitor || !this.graph) return
    const { offsetHz, widthHz, on, volume, agc } = this.listen
    // Plain playback is heard as recorded; the AGC only levels a Listen.
    if (this.recording.iq) {
      this.graph.tune(offsetHz ?? 0)
      this.monitor.set(IQ_TONE_HZ, on ? widthHz : 0, true, volume, agc && on)
    } else {
      const center = offsetHz === null ? 600 : Math.abs(offsetHz)
      this.monitor.set(center, on ? widthHz : 0, true, volume, agc && on)
    }
  }
}

function passThrough(context: AudioContext): Graph {
  const node = context.createGain()
  return { input: node, output: node, tune: () => {}, dispose: () => node.disconnect() }
}

/** `input` (stereo I/Q) → the station at `tune(offsetHz)` as a real tone at IQ_TONE_HZ. */
export function weaver(context: BaseAudioContext): Graph {
  const nodes: AudioNode[] = []
  const keep = <T extends AudioNode>(node: T) => {
    nodes.push(node)
    return node
  }
  const gain = (value: number) => {
    const node = keep(context.createGain())
    node.gain.value = value
    return node
  }
  const wave = (cosine: boolean) =>
    context.createPeriodicWave(new Float32Array(cosine ? [0, 1] : [0, 0]), new Float32Array(cosine ? [0, 0] : [0, 1]), {
      disableNormalization: true,
    })
  const oscillator = (cosine: boolean, hz: number) => {
    const node = keep(context.createOscillator())
    node.setPeriodicWave(wave(cosine))
    node.frequency.value = hz
    return node
  }
  /** Multiplies `signal` by `carrier`. */
  const mix = (signal: AudioNode, carrier: AudioNode) => {
    const node = gain(0)
    signal.connect(node)
    carrier.connect(node.gain)
    return node
  }
  const lowPass = (from: AudioNode) => {
    let tail = from
    // Fourth-order Butterworth: two biquads.
    for (const q of [0.5412, 1.3066]) {
      const stage = keep(context.createBiquadFilter())
      stage.type = "lowpass"
      stage.frequency.value = IQ_HALF_WIDTH_HZ
      stage.Q.value = q
      tail.connect(stage)
      tail = stage
    }
    return tail
  }

  const input = gain(1)
  input.channelCount = 2
  input.channelCountMode = "explicit"
  const split = keep(context.createChannelSplitter(2))
  input.connect(split)
  const i = gain(1)
  const q = gain(1)
  split.connect(i, 0)
  split.connect(q, 1)

  // Down: z · e^{-jωt}. ω may be negative; its sign goes on the sine.
  const downCos = oscillator(true, 0)
  const downSin = oscillator(false, 0)
  const sign = gain(1)
  downSin.connect(sign)
  const minusSign = gain(-1)
  sign.connect(minusSign)
  const iBase = gain(1)
  const qBase = gain(1)
  mix(i, downCos).connect(iBase)
  mix(q, sign).connect(iBase)
  mix(q, downCos).connect(qBase)
  mix(i, minusSign).connect(qBase)

  // Up: Re{z · e^{jΩt}} = I cos Ωt − Q sin Ωt.
  const upCos = oscillator(true, IQ_TONE_HZ)
  const upSin = oscillator(false, IQ_TONE_HZ)
  const minusUpSin = gain(-1)
  upSin.connect(minusUpSin)
  const output = gain(1)
  mix(lowPass(iBase), upCos).connect(output)
  mix(lowPass(qBase), minusUpSin).connect(output)

  const start = context.currentTime + 0.01
  for (const osc of [downCos, downSin, upCos, upSin]) osc.start(start)

  return {
    input,
    output,
    tune(offsetHz: number) {
      const hz = Math.abs(offsetHz)
      const now = context.currentTime
      downCos.frequency.setValueAtTime(hz, now)
      downSin.frequency.setValueAtTime(hz, now)
      sign.gain.setValueAtTime(offsetHz < 0 ? -1 : 1, now)
    },
    dispose() {
      for (const node of nodes) {
        if (node instanceof OscillatorNode) {
          try {
            node.stop()
          } catch {
            // Not started.
          }
        }
        node.disconnect()
      }
    },
  }
}
