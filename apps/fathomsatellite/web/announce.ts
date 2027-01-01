// What to say about coming passes. No DOM and no clock here, apart from the
// voice at the end.
import type { Shared } from "./partners.ts"
import { clock, span, type Pass } from "./passes.ts"

export type Kind = "soon" | "rise" | "sharedsoon" | "shared" | "set"
export const KINDS: readonly (readonly [Kind, string])[] = [["soon", "Before it rises"], ["rise", "As it rises"], ["sharedsoon", "Before a shared pass"], ["shared", "When a shared pass begins"], ["set", "When it has set"]]
export type How = "off" | "text" | "speech"

export const SPELLINGS = [["letters", "Letter by letter"], ["words", "Phonetic (Alfa, Bravo, Charlie)"]] as const
export interface Speech {
  /** A voice of this device by its name, or empty for the one that fits the words. */
  voice: string
  /** 1 is the voice's own speed and pitch. */
  rate: number
  pitch: number
  /** 0 to 1. */
  volume: number
  /** How a partner's call is read. */
  spelling: (typeof SPELLINGS)[number][0]
}
export const USUAL_SPEECH: Speech = { voice: "", rate: 1, pitch: 1, volume: 1, spelling: "letters" }
/** Slower or faster than this is hard to follow, and some voices refuse it. */
export const RANGES = { rate: [0.5, 2], pitch: [0.5, 1.5], volume: [0, 1] } as const

export interface Announce {
  how: How
  speech: Speech
  /** Minutes before a pass. 0 leaves the early announcement out. */
  leadMin: number
  /** The words for each event. Empty says nothing. */
  words: Record<Kind, string>
}

export const DEFAULT_ANNOUNCE: Announce = {
  how: "text",
  speech: USUAL_SPEECH,
  leadMin: 5,
  words: {
    soon: "{name} rises in {lead} in the {direction}, peaking at {peak} degrees",
    rise: "{name} is rising in the {direction}",
    sharedsoon: "{name} is shared with {partner} in {lead}, for {shared}",
    shared: "{name} is shared with {partner} for {shared}",
    set: "{name} has set",
  },
}

/** Events stay for this long. A page in the background may look only once a minute. */
export const HOLD_S = 90

const DIRECTIONS = ["north", "north-east", "east", "south-east", "south", "south-west", "west", "north-west"]
const direction = (azimuth: number) => DIRECTIONS[Math.round(azimuth / 45) % 8]!

const FILL: Record<string, (p: Pass, kind: Kind, leadMin: number, local: boolean, with_?: Shared) => string> = {
  name: p => p.name,
  lead: (_p, _k, lead) => `${lead} ${lead === 1 ? "minute" : "minutes"}`,
  time: (p, kind, _l, local, with_) => clock(kind === "set" ? p.end : with_?.start ?? p.start, local).slice(11, 16) + (local ? "" : " UTC"),
  direction: (p, kind) => direction(kind === "set" ? p.endAzimuth : p.startAzimuth),
  azimuth: (p, kind) => String(Math.round(kind === "set" ? p.endAzimuth : p.startAzimuth) % 360),
  peak: p => String(Math.round(p.peakElevation)),
  peakdirection: p => direction(p.peakAzimuth),
  partner: (_p, _k, _l, _c, with_) => with_?.call ?? "a partner",
  shared: (_p, _k, _l, _c, with_) => with_ ? span(with_.end - with_.start) : "some time",
}
export const PLACEHOLDERS = Object.keys(FILL).map(k => `{${k}}`)

/** Words in braces that mean nothing here. */
export const unknownWords = (text: string) => (text.match(/\{[^{}]*\}/g) ?? []).filter(w => !PLACEHOLDERS.includes(w.toLowerCase()))

/** The words for one event, with what is in braces filled in. */
export function wording(template: string, pass: Pass, kind: Kind, leadMin: number, local: boolean, with_?: Shared): string {
  return template.replace(/\{([^{}]*)\}/g, (whole, key: string) => FILL[key.toLowerCase()]?.(pass, kind, leadMin, local, with_) ?? whole).trim()
}

export interface Said { satellite: number; kind: Kind; at: number; text: string; partner?: string }

/** Events of the last minute and a half, in the order they happened. */
export function events(passes: readonly Pass[], now: number, a: Announce, local: boolean, sharedIn: (p: Pass) => readonly Shared[] = () => []): Said[] {
  if (a.how === "off") return []
  return passes
    .flatMap(p => {
      const list: [Kind, number, Shared?][] = sharedIn(p).flatMap(w => [["shared", w.start, w], ...(a.leadMin > 0 ? [["sharedsoon", w.start - a.leadMin * 60, w]] : [])] as [Kind, number, Shared][])
      if (!p.upAtStart) {
        if (a.leadMin > 0) list.push(["soon", p.start - a.leadMin * 60])
        list.push(["rise", p.start])
      }
      if (!p.upAtEnd) list.push(["set", p.end])
      return list
        .filter(([, at]) => at <= now && at > now - HOLD_S)
        .map(([kind, at, w]): Said => ({ satellite: p.satellite, kind, at, text: wording(a.words[kind], p, kind, a.leadMin, local, w), ...(w && { partner: w.call }) }))
    })
    .filter(e => e.text)
    .sort((x, y) => x.at - y.at)
}

/** The events not said yet. A later search may move a pass by some seconds. */
export const unsaid = (found: readonly Said[], said: readonly Said[]) =>
  found.filter(e => !said.some(s => s.satellite === e.satellite && s.kind === e.kind && s.partner === e.partner && Math.abs(s.at - e.at) < 600))

const text = (v: unknown, other: string) => typeof v === "string" ? v.slice(0, 200) : other

function parseSpeech(v: unknown): Speech {
  const s = (v && typeof v === "object" ? v : {}) as Partial<Record<keyof Speech, unknown>>
  const number = (key: keyof typeof RANGES) => {
    const n = s[key]
    return typeof n === "number" && n >= RANGES[key][0] && n <= RANGES[key][1] ? n : USUAL_SPEECH[key]
  }
  return { voice: text(s.voice, ""), rate: number("rate"), pitch: number("pitch"), volume: number("volume"), spelling: s.spelling === "words" ? "words" : "letters" }
}

/** Stored choices, with a default for anything missing or out of range. */
export function parseAnnounce(v: unknown): Announce {
  const a = (v && typeof v === "object" ? v : {}) as { how?: unknown; speech?: unknown; leadMin?: unknown; words?: Partial<Record<Kind, unknown>> | null }
  const { words } = DEFAULT_ANNOUNCE
  return {
    how: a.how === "off" || a.how === "speech" ? a.how : "text",
    speech: parseSpeech(a.speech),
    leadMin: typeof a.leadMin === "number" && a.leadMin >= 0 && a.leadMin <= 60 ? a.leadMin : DEFAULT_ANNOUNCE.leadMin,
    words: { soon: text(a.words?.soon, words.soon), rise: text(a.words?.rise, words.rise), sharedsoon: text(a.words?.sharedsoon, words.sharedsoon), shared: text(a.words?.shared, words.shared), set: text(a.words?.set, words.set) },
  }
}

/**
 * Voices that speak on this device. Some browsers also list voices that send
 * the words to a service, and those are never used.
 */
const localVoice = (english: boolean, name = "") => typeof speechSynthesis === "undefined" ? undefined : pickVoice(speechSynthesis.getVoices(), english, name)

/** The names of this device's own voices, each once. */
export const voiceNames = (voices: readonly Pick<SpeechSynthesisVoice, "localService" | "name">[]) =>
  [...new Set(voices.filter(v => v.localService).map(v => v.name))].sort((a, b) => a.localeCompare(b))
export const ownVoices = () => typeof speechSynthesis === "undefined" ? [] : voiceNames(speechSynthesis.getVoices())

/** The voice called `name`, or the device's first choice among its own voices, and for English words an English one if there is any. */
export function pickVoice<V extends Pick<SpeechSynthesisVoice, "localService" | "default" | "lang" | "name">>(voices: readonly V[], english: boolean, name = ""): V | undefined {
  const own = voices.filter(v => v.localService)
  const chosen = name ? own.find(v => v.name === name) : undefined
  if (chosen) return chosen
  const fit = english ? own.filter(v => /^en\b/i.test(v.lang)) : []
  const from = fit.length ? fit : own
  return from.find(v => v.default) ?? from[0]
}

/** Whether the words are still the ones the page starts with, which are English. */
export const isFirstWording = (words: Announce["words"]) => KINDS.every(([k]) => words[k] === "" || words[k] === DEFAULT_ANNOUNCE.words[k])

const LETTERS = "Alfa Bravo Charlie Delta Echo Foxtrot Golf Hotel India Juliett Kilo Lima Mike November Oscar Papa Quebec Romeo Sierra Tango Uniform Victor Whiskey X-ray Yankee Zulu".split(" ")

/** A call, one sign after the other. */
export const spelled = (call: string, how: Speech["spelling"]) =>
  [...call.toUpperCase()].map(c => c === "/" ? "stroke" : how === "words" && /[A-Z]/.test(c) ? LETTERS[c.charCodeAt(0) - 65] : c).join(" ")

/** What was found, as it is read aloud: partners' calls are spelled. */
export const aloud = (found: readonly Pick<Said, "text" | "partner">[], how: Speech["spelling"]) =>
  found.map(e => e.partner ? e.text.replaceAll(e.partner, () => spelled(e.partner!, how)) : e.text).join(". ")

/** Say `words` aloud. False when this device has no voice of its own. */
export function speak(words: string, english: boolean, how: Speech): boolean {
  const voice = localVoice(english, how.voice)
  if (!voice) return false
  const u = new SpeechSynthesisUtterance(words)
  u.voice = voice
  u.lang = voice.lang
  u.rate = how.rate
  u.pitch = how.pitch
  u.volume = how.volume
  speechSynthesis.speak(u)
  return true
}
