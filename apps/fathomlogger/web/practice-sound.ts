// The sound of a practice: Morse, voices or RTTY with some noise behind it, on
// the computer's usual output. No sound device is chosen here, and never the
// radio's. Only voices on this computer speak.
import { keying, NAMES, type Heard } from "./practice.ts"
import { kindOf, spoken, teleprinted } from "./practice-modes.ts"
import { PITCHES, RATES } from "./speech.ts"

/** The pitch of the operator's own sending. */
const PITCH_HZ = 600
/** The two tones of RTTY, 170 Hz apart. */
const MARK_HZ = 1275
const SPACE_HZ = 1445
/** What the noise comes through, as a receiver's filter for the mode: its middle and how narrow it is. */
const FILTERS = { cw: [PITCH_HZ, 1.5], phone: [1300, 0.5], text: [1360, 3] } as const
const between = (n: number, [low, high]: readonly [number, number]) => Math.min(high, Math.max(low, n))
/** The English voices of this computer, or all of its own when none is. */
const voices = (): SpeechSynthesisVoice[] => {
  const own = typeof speechSynthesis === "undefined" ? [] : speechSynthesis.getVoices().filter((v) => v.localService)
  const english = own.filter((v) => /^en/i.test(v.lang))
  return english.length ? english : own
}
/** A keyed tone without clicks needs soft edges. */
const EDGE_S = 0.004

export class PracticeSound {
  private context: AudioContext | null = null
  private noise: GainNode | null = null
  private filter: BiquadFilterNode | null = null
  private mode = "CW"
  private playing = new Set<OscillatorNode>()
  /** Stations that speak in a moment. */
  private waiting = new Set<ReturnType<typeof setTimeout>>()

  /** A page may make a sound only after a press, so this is called by one. */
  wake(noise: number): void {
    if (!this.context) {
      const c = (this.context = new AudioContext())
      const second = c.createBuffer(1, 2 * c.sampleRate, c.sampleRate)
      const samples = second.getChannelData(0)
      for (let n = 0; n < samples.length; n++) samples[n] = 2 * Math.random() - 1
      const hiss = new AudioBufferSourceNode(c, { buffer: second, loop: true })
      // As through a receiver's CW filter.
      const filter = (this.filter = new BiquadFilterNode(c, { type: "bandpass" }))
      this.tune(this.mode)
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

  tune(mode: string): void {
    this.mode = mode
    const [hz, q] = FILTERS[kindOf(mode)]
    if (!this.filter) return
    this.filter.frequency.value = hz
    this.filter.Q.value = q
  }

  /** Whether a station can be heard in this mode. PSK has no sound here. */
  heard(mode: string): boolean {
    return kindOf(mode) === "phone" ? voices().length > 0 : mode === "CW" || mode === "RTTY"
  }

  /** Whether a voice speaks or is about to. */
  speaking(): boolean {
    return this.waiting.size > 0 || (typeof speechSynthesis !== "undefined" && kindOf(this.mode) === "phone" && (speechSynthesis.speaking || speechSynthesis.pending))
  }

  private speak(sound: Heard): void {
    const all = voices()
    if (!all.length) return
    const wait = setTimeout(() => {
      this.waiting.delete(wait)
      const said = new SpeechSynthesisUtterance(spoken(sound.text, NAMES))
      // A station keeps its voice, and the operator has the usual one.
      const voice = sound.from === "me" ? (all.find((v) => v.default) ?? all[0]!) : all[[...sound.from].reduce((n, l) => n + l.charCodeAt(0), 0) % all.length]!
      Object.assign(said, { voice, lang: voice.lang, volume: Math.min(1, 0.4 + 0.8 * sound.level), rate: between(sound.speed, RATES), pitch: between(1 + sound.offsetHz / 300, PITCHES) })
      speechSynthesis.speak(said)
    }, Math.max(0, sound.inMs))
    this.waiting.add(wait)
  }

  private teleprint(c: AudioContext, sound: Heard): void {
    const from = c.currentTime + 0.02 + sound.inMs / 1000
    const soonest = c.currentTime + 0.005
    const tone = new OscillatorNode(c, { frequency: MARK_HZ + sound.offsetHz })
    const key = new GainNode(c, { gain: 0.2 * sound.level })
    const codes = teleprinted(sound.text)
    // A start bit, five of the letter and one and a half to stop.
    const bit = 1 / 45.45
    codes.forEach((code, n) => {
      const start = from + n * 7.5 * bit
      const set = (at: number, mark: boolean) => at >= soonest && tone.frequency.setValueAtTime((mark ? MARK_HZ : SPACE_HZ) + sound.offsetHz, at)
      set(start, false)
      for (let b = 0; b < 5; b++) set(start + (b + 1) * bit, (code & (1 << b)) !== 0)
      set(start + 6 * bit, true)
    })
    tone.connect(key).connect(c.destination)
    tone.onended = () => this.playing.delete(tone)
    tone.start(Math.max(from, soonest))
    tone.stop(Math.max(from + codes.length * 7.5 * bit, soonest) + 0.05)
    this.playing.add(tone)
  }

  play(sounds: Heard[]): void {
    const c = this.context
    if (!c) return
    for (const sound of sounds) {
      // Nobody is heard while the operator sends.
      if (sound.from === "me") this.hush()
      if (kindOf(sound.mode) === "phone") this.speak(sound)
      if (sound.mode === "RTTY") this.teleprint(c, sound)
      if (sound.mode !== "CW") continue
      const { down, ms } = keying(sound.text, sound.speed)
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

  /** End every tone and voice now. The noise goes on. */
  hush(): void {
    for (const wait of this.waiting) clearTimeout(wait)
    this.waiting.clear()
    if (typeof speechSynthesis !== "undefined") speechSynthesis.cancel()
    for (const tone of this.playing) tone.stop()
    this.playing.clear()
  }
}
