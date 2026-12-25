// A library of alert sounds. Each is made as it plays, from a tune, a voice
// and a height, so there are no recordings and nobody else's work in it.

/** A note: half steps from the base, and seconds. Null is a rest. */
type Note = readonly [number | null, number]

const each = (steps: number[], seconds: number): Note[] => steps.map((s) => [s, seconds])
/** Letters in Morse code, in dots of 70 ms. */
const morse = (letters: string): Note[] =>
  letters.split(" ").flatMap((letter, i) => [
    ...(i ? [[null, 0.21] as Note] : []),
    ...[...letter].flatMap((mark, at): Note[] => [...(at ? [[null, 0.07] as Note] : []), [0, mark === "-" ? 0.21 : 0.07]]),
  ])
/** A short rest between notes that would run together. */
const apart = (notes: Note[], rest = 0.05): Note[] => notes.flatMap((n, i): Note[] => (i ? [[null, rest], n] : [n]))

export const TUNES = {
  one: ["One note", each([0], 0.25)],
  two: ["Two notes", apart(each([0, 0], 0.12))],
  three: ["Three notes", apart(each([0, 0, 0], 0.1))],
  four: ["Quick four", apart(each([0, 0, 0, 0], 0.06), 0.04)],
  rise: ["Rising", apart(each([0, 7], 0.14))],
  fall: ["Falling", apart(each([7, 0], 0.14))],
  chordUp: ["Rising chord", apart(each([0, 4, 7], 0.12))],
  chordDown: ["Falling chord", apart(each([7, 4, 0], 0.12))],
  arch: ["Up and back", apart(each([0, 7, 0], 0.12))],
  dip: ["Down and back", apart(each([7, 0, 7], 0.12))],
  octave: ["Octave", apart(each([0, 12], 0.16))],
  ladder: ["Ladder", apart(each([0, 2, 4, 5, 7], 0.08), 0.02)],
  sway: ["Two by turns", apart(each([0, 5, 0, 5], 0.12))],
  cq: ["CQ in Morse", morse("-.-. --.-")],
  dx: ["DX in Morse", morse("-.. -..-")],
} as const satisfies Record<string, readonly [string, readonly Note[]]>

/** The wave, the overtones as [ratio, level], and seconds a note rings on. */
type Voice = { wave: OscillatorType; parts: readonly (readonly [number, number])[]; ring: number }
export const VOICES = {
  plain: ["Plain", { wave: "sine", parts: [[1, 0.4]], ring: 0 }],
  soft: ["Soft", { wave: "triangle", parts: [[1, 0.4]], ring: 0 }],
  reed: ["Reed", { wave: "sawtooth", parts: [[1, 0.18]], ring: 0 }],
  buzzer: ["Buzzer", { wave: "square", parts: [[1, 0.14]], ring: 0 }],
  bell: ["Bell", { wave: "sine", parts: [[1, 0.22], [2.76, 0.09], [5.4, 0.03]], ring: 0.4 }],
  chime: ["Chime", { wave: "sine", parts: [[1, 0.24], [2, 0.1], [3, 0.05]], ring: 0.3 }],
} as const satisfies Record<string, readonly [string, Voice]>

export const HEIGHTS = { low: ["Low", 440], middle: ["Middle", 660], high: ["High", 988] } as const

export type Sound = { tune: keyof typeof TUNES; voice: keyof typeof VOICES; height: keyof typeof HEIGHTS }
export const keysOf = <T extends object>(from: T) => Object.keys(from) as (keyof T)[]
export const HOW_MANY = keysOf(TUNES).length * keysOf(VOICES).length * keysOf(HEIGHTS).length

export const soundName = (s: Sound) => `${TUNES[s.tune][0]}, ${VOICES[s.voice][0].toLowerCase()}, ${HEIGHTS[s.height][0].toLowerCase()}`

/** A saved sound, or null for anything else. */
export function readTone(value: unknown): Sound | null {
  const s = value as Partial<Sound> | null
  const has = (from: object, key: unknown) => typeof key === "string" && Object.hasOwn(from, key)
  return s && has(TUNES, s.tune) && has(VOICES, s.voice) && has(HEIGHTS, s.height) ? { tune: s.tune!, voice: s.voice!, height: s.height! } : null
}

/** One wave to play: when it starts and ends, its pitch, level, and whether it dies away. */
export type Wave = { from: number; to: number; hz: number; level: number; wave: OscillatorType; rings: boolean }

/** What to play, in seconds from the start. */
export function waves(s: Sound): Wave[] {
  const voice: Voice = VOICES[s.voice][1]
  const out: Wave[] = []
  let at = 0
  for (const [step, seconds] of TUNES[s.tune][1] as readonly Note[]) {
    if (step !== null) {
      const hz = HEIGHTS[s.height][1] * 2 ** (step / 12)
      for (const [ratio, level] of voice.parts) out.push({ from: at, to: at + seconds + voice.ring, hz: hz * ratio, level, wave: voice.wave, rings: voice.ring > 0 })
    }
    at += seconds
  }
  return out
}

export function playWaves(on: BaseAudioContext, sound: Wave[], volume: number): void {
  const start = on.currentTime + 0.02
  for (const w of sound) {
    const tone = on.createOscillator()
    const level = on.createGain()
    tone.type = w.wave
    tone.frequency.value = w.hz
    const [from, to] = [start + w.from, start + w.to]
    // Short ramps keep each note from clicking.
    level.gain.setValueAtTime(0, from)
    level.gain.linearRampToValueAtTime(volume * w.level, from + 0.01)
    if (!w.rings) level.gain.setValueAtTime(volume * w.level, to - 0.02)
    level.gain.linearRampToValueAtTime(0, to)
    tone.connect(level).connect(on.destination)
    tone.start(from)
    tone.stop(to)
  }
}
