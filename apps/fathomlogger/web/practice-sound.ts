// The sound of a practice: Morse with some noise behind it, on the computer's
// usual output. No sound device is chosen here, and never the radio's.
import { keying, type Heard } from "./practice.ts"

/** The pitch of the operator's own sending. */
const PITCH_HZ = 600
/** A keyed tone without clicks needs soft edges. */
const EDGE_S = 0.004

export class PracticeSound {
  private context: AudioContext | null = null
  private noise: GainNode | null = null
  private playing = new Set<OscillatorNode>()

  /** A page may make a sound only after a press, so this is called by one. */
  wake(noise: number): void {
    if (!this.context) {
      const c = (this.context = new AudioContext())
      const second = c.createBuffer(1, 2 * c.sampleRate, c.sampleRate)
      const samples = second.getChannelData(0)
      for (let n = 0; n < samples.length; n++) samples[n] = 2 * Math.random() - 1
      const hiss = new AudioBufferSourceNode(c, { buffer: second, loop: true })
      // As through a receiver's CW filter.
      const filter = new BiquadFilterNode(c, { type: "bandpass", frequency: PITCH_HZ, Q: 1.5 })
      this.noise = new GainNode(c, { gain: 0 })
      hiss.connect(filter).connect(this.noise).connect(c.destination)
      hiss.start()
    }
    void this.context.resume()
    this.level(noise)
  }

  level(noise: number): void {
    if (this.context && this.noise) this.noise.gain.setTargetAtTime(0.3 * noise, this.context.currentTime, 0.05)
  }

  play(sounds: Heard[]): void {
    const c = this.context
    if (!c) return
    for (const sound of sounds) {
      // Nobody is heard while the operator sends.
      if (sound.from === "me") this.hush()
      const { down, ms } = keying(sound.text, sound.wpm)
      if (!down.length) continue
      const from = c.currentTime + 0.02 + sound.inMs / 1000
      // A message that goes on is under way already.
      const soonest = c.currentTime + 0.005
      const tone = new OscillatorNode(c, { frequency: PITCH_HZ + sound.offsetHz })
      const key = new GainNode(c, { gain: 0 })
      const loud = 0.35 * sound.level
      for (const [start, end] of down) {
        const on = Math.max(from + start / 1000, soonest)
        if (from + end / 1000 < on + 2 * EDGE_S) continue
        key.gain.setValueAtTime(0, on)
        key.gain.linearRampToValueAtTime(loud, on + EDGE_S)
        key.gain.setValueAtTime(loud, from + end / 1000 - EDGE_S)
        key.gain.linearRampToValueAtTime(0, from + end / 1000)
      }
      tone.connect(key).connect(c.destination)
      tone.onended = () => this.playing.delete(tone)
      tone.start(Math.max(from, soonest))
      tone.stop(Math.max(from + ms / 1000, soonest) + 0.05)
      this.playing.add(tone)
    }
  }

  /** End every tone now. The noise goes on. */
  hush(): void {
    for (const tone of this.playing) tone.stop()
    this.playing.clear()
  }
}
