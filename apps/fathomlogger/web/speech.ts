// How alerts are read aloud: which voice, how fast and high, how loud, and how
// a call or a grid is spelled. Only voices on this computer are used.

export const SPELLINGS = [["letters", "Letter by letter"], ["words", "Alfa, Bravo, Charlie"]] as const
export type Spelling = (typeof SPELLINGS)[number][0]

export type Speech = {
  /** A voice of this computer by its name, or empty for its usual one. */
  voice: string
  /** 1 is the voice's own speed and pitch. */
  rate: number
  pitch: number
  /** 0 to 1. */
  volume: number
  spelling: Spelling
}

export const USUAL_SPEECH: Speech = { voice: "", rate: 1, pitch: 1, volume: 0.5, spelling: "letters" }
/** Slower or faster than this is hard to follow, and some voices refuse it. */
export const RATES = [0.5, 2] as const
export const PITCHES = [0.5, 1.5] as const

/** Saved choices, with the usual one for anything missing or out of range. `volume` is that of the sounds, which speech once shared. */
export function readSpeech(saved: unknown, volume: number): Speech {
  const s = (saved && typeof saved === "object" ? saved : {}) as Partial<Speech>
  const number = (value: unknown, [low, high]: readonly [number, number], other: number) =>
    typeof value === "number" && value >= low && value <= high ? value : other
  return {
    voice: typeof s.voice === "string" ? s.voice.slice(0, 200) : "",
    rate: number(s.rate, RATES, 1),
    pitch: number(s.pitch, PITCHES, 1),
    volume: number(s.volume, [0, 1], volume),
    spelling: s.spelling === "words" ? "words" : "letters",
  }
}

const LETTERS = "Alfa Bravo Charlie Delta Echo Foxtrot Golf Hotel India Juliett Kilo Lima Mike November Oscar Papa Quebec Romeo Sierra Tango Uniform Victor Whiskey X-ray Yankee Zulu".split(" ")

const sign = (c: string, how: Spelling) =>
  c === "/" ? "stroke" : how === "words" && /[A-Z]/.test(c) ? LETTERS[c.charCodeAt(0) - 65] : c

/** A call or a grid, one sign after the other. */
export const spelled = (text: string, how: Spelling) => [...text.toUpperCase()].map((c) => sign(c, how)).join(" ")

/** The same text with every grid in it spelled. */
export const gridsSpelled = (text: string, how: Spelling) => text.replace(/\b[A-R]{2}\d{2}(?:[A-X]{2})?\b/gi, (grid) => spelled(grid, how))

/**
 * The voice to use, or undefined. Some systems also list voices that send the
 * words to a service, and those are never used.
 */
export function localVoice<V extends { localService: boolean; default: boolean; name: string }>(voices: readonly V[], name = ""): V | undefined {
  const local = voices.filter((v) => v.localService)
  return local.find((v) => name && v.name === name) ?? local.find((v) => v.default) ?? local[0]
}

/** The names to choose from, each once. */
export const voiceNames = (voices: readonly { localService: boolean; name: string }[]) =>
  [...new Set(voices.filter((v) => v.localService).map((v) => v.name))].sort((a, b) => a.localeCompare(b))

/** The sound outputs that came and went, by their names, or null when they are the same. */
export function outputsChanged(before: readonly string[], now: readonly string[], output = ""): string | null {
  const less = (from: readonly string[], those: readonly string[]) => {
    const left = [...those]
    return from.filter((name) => {
      const at = left.indexOf(name)
      if (at >= 0) left.splice(at, 1)
      return at < 0
    })
  }
  const [came, went] = [less(now, before), less(before, now)]
  if (!came.length && !went.length) return null
  // Without leave to use a microphone, a window sees outputs and not their names.
  const names = (all: string[]) => (all.every(Boolean) ? all.join(", ") : all.length === 1 ? "a sound output" : `${all.length} sound outputs`)
  const said = [came.length && `${names(came)} came`, went.length && `${names(went)} went`].filter(Boolean).join(" and ")
  const who = output ? `Alert sounds play on ${output}. Speech plays` : "Alerts play"
  return `${said[0].toUpperCase()}${said.slice(1)}. ${who} on this computer's default output, so make sure that it is not the radio's`
}
