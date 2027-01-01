import type { Engine } from "./engine.ts"
import { isStereo, type Heard, type Receiver } from "./recording.ts"

/** Audio rate of the page. */
const RATE = 48000
/** How far behind a live receiver it starts to play, and how often in a row it may fail to keep up. */
const BEHIND_S = 0.5
const LATE = 20
/** Seconds of capture read at a time, and kept ready ahead of the speaker. */
const PIECE_S = 0.1
const AHEAD_S = 0.5

/**
 * What there is to play. A live receiver gives more as time goes on, and its
 * oldest samples go.
 */
export interface Reel { first: number; end: number; live: boolean }

/**
 * Plays every receiver from one place in the recording, in step. It reads
 * the file a piece at a time, so a long recording is never held in memory.
 */
export class Player {
  private context: AudioContext | null = null
  private gains = new Map<number, GainNode>()
  /** When each receiver's last audio ends, so pieces never overlap. */
  private ends = new Map<number, number>()
  private next = 0
  /** What receivers noticed in audio that has not been heard yet. */
  private pending: Heard[] = []
  private began = { time: 0, sample: 0 }
  /** Changes on every start and stop, so an old loop ends itself. */
  private run = 0
  playing = false
  /** Pieces that came too late although their samples were there. */
  private late = 0
  /** What receivers for broadcast stations last said: `stereo` and `station` of the engine. */
  radio: Record<number, { stereo: number; station: string }> = {}

  constructor(
    private engine: Engine, private rate: number, private reel: () => Reel, private stopped: (why: string) => void,
  ) {}

  /** The sample being heard now. */
  position(): number {
    if (!this.playing || !this.context) return this.began.sample
    const played = Math.max(0, this.context.currentTime - this.began.time) * this.rate
    return Math.min(this.reel().end, Math.round(this.began.sample + played))
  }

  /** What the receivers noticed up to what is being heard now. */
  due(): Heard[] {
    const now = this.position()
    const count = this.pending.findIndex(e => e.sample > now)
    return this.pending.splice(0, count < 0 ? this.pending.length : count)
  }

  /** Volumes take effect at once, without restarting. */
  setVolumes(receivers: readonly Receiver[]) {
    for (const r of receivers) {
      const gain = this.gains.get(r.id)
      if (gain) gain.gain.value = r.muted ? 0 : r.volume
    }
  }

  async play(sample: number, receivers: readonly Receiver[]) {
    this.stop()
    const run = this.run
    const context = this.context ??= new AudioContext({ sampleRate: RATE })
    await context.resume()
    if (run !== this.run) return
    // New gains for every start: closing the old ones silences what was queued.
    for (const r of receivers) {
      const gain = context.createGain()
      gain.connect(context.destination)
      this.gains.set(r.id, gain)
    }
    this.setVolumes(receivers)
    this.engine.restart()
    this.radio = {}
    this.next = sample
    this.began = { time: context.currentTime + 0.1, sample }
    this.playing = true
    this.late = 0
    try {
      while (run === this.run) {
        const ready = this.began.time + (this.next - this.began.sample) / this.rate - context.currentTime
        const reel = this.reel()
        if (reel.live) {
          if (reel.end - this.next < this.rate * PIECE_S) {
            await new Promise(done => setTimeout(done, 20))
            continue
          }
          // The speaker ran out: samples were lost, the clocks differ, or
          // this device is slow. Go on from here, or from now when this
          // part is gone.
          if (ready < 0.02) {
            this.late = reel.end - this.next > this.rate ? this.late + 1 : 0
            if (this.late > LATE) throw Error("This device is too slow for this many receivers. Remove one and press Play again.")
            if (this.next < reel.first) this.next = this.newest()
            this.began = { time: context.currentTime + BEHIND_S / 2, sample: this.next }
          }
        }
        if (this.next >= reel.end) {
          if (ready <= 0) { this.stop(); this.stopped("") }
        } else if (ready < AHEAD_S) {
          await this.piece(context, receivers, run)
          if (run === this.run && !reel.live && ready < -1) throw Error("This device is too slow for this many receivers. Remove one and press Play again.")
          continue
        }
        await new Promise(done => setTimeout(done, 40))
      }
    } catch (e) {
      if (run !== this.run) return
      this.stop()
      this.stopped(e instanceof Error ? e.message : String(e))
    }
  }

  private async piece(context: AudioContext, receivers: readonly Receiver[], run: number) {
    const from = this.next
    const to = Math.min(this.reel().end, from + Math.round(this.rate * PIECE_S))
    const heard = await this.engine.listen(from, to)
    if (run !== this.run) return
    this.next = to
    const at = this.began.time + (from - this.began.sample) / this.rate
    for (const r of receivers) {
      const part = heard.receivers.find(p => p.id === r.id)
      if (!part) continue
      const { audio } = part
      this.radio[r.id] = { stereo: part.stereo, station: part.station }
      const channels = isStereo(r.mode) ? 2 : 1
      const length = Math.floor(audio.length / channels)
      const gain = this.gains.get(r.id)
      if (length === 0 || !gain) continue
      const buffer = context.createBuffer(channels, length, RATE)
      // FM noise goes past full scale.
      const safe = Float32Array.from(audio, v => Math.max(-1, Math.min(1, v)))
      for (let c = 0; c < channels; c += 1) buffer.copyToChannel(safe.subarray(c * length, (c + 1) * length), c)
      const source = context.createBufferSource()
      source.buffer = buffer
      source.connect(gain)
      // Follow straight on from the last piece unless the squelch left a hole.
      const end = this.ends.get(r.id) ?? 0
      const start = Math.max(end > at - PIECE_S / 2 ? end : at, context.currentTime)
      source.start(start)
      this.ends.set(r.id, start + buffer.duration)
    }
    this.pending.push(...heard.events)
  }

  stop() {
    const sample = this.position()
    this.run += 1
    this.playing = false
    this.began = { time: 0, sample }
    for (const gain of this.gains.values()) gain.disconnect()
    this.gains.clear()
    this.pending = []
    this.ends.clear()
  }

  /** Where to play to hear a live receiver as it comes. */
  newest() {
    const { first, end } = this.reel()
    return Math.max(first, Math.round(end - BEHIND_S * this.rate))
  }

  /** Move while stopped. */
  seek(sample: number) {
    this.began = { time: 0, sample }
  }

  close() {
    this.stop()
    void this.context?.close()
    this.context = null
  }
}
