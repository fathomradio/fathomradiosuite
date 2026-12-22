// What to say about coming passes. No DOM and no clock here, apart from the
// voice at the end.
import type { Shared } from "./partners.ts"
import { clock, span, type Pass } from "./passes.ts"

export type Kind = "soon" | "rise" | "sharedsoon" | "shared" | "set"
export const KINDS: readonly (readonly [Kind, string])[] = [["soon", "Before it rises"], ["rise", "As it rises"], ["sharedsoon", "Before a partner has it too"], ["shared", "When a partner has it too"], ["set", "When it has set"]]
export type How = "off" | "text" | "speech"

export interface Announce {
  how: How
  /** Minutes before a pass. 0 leaves the early announcement out. */
  leadMin: number
  /** The words for each event. Empty says nothing. */
  words: Record<Kind, string>
}

export const DEFAULT_ANNOUNCE: Announce = {
  how: "text",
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

/** Stored choices, with a default for anything missing or out of range. */
export function parseAnnounce(v: unknown): Announce {
  const a = (v && typeof v === "object" ? v : {}) as { how?: unknown; leadMin?: unknown; words?: Partial<Record<Kind, unknown>> | null }
  const { words } = DEFAULT_ANNOUNCE
  return {
    how: a.how === "off" || a.how === "speech" ? a.how : "text",
    leadMin: typeof a.leadMin === "number" && a.leadMin >= 0 && a.leadMin <= 60 ? a.leadMin : DEFAULT_ANNOUNCE.leadMin,
    words: { soon: text(a.words?.soon, words.soon), rise: text(a.words?.rise, words.rise), sharedsoon: text(a.words?.sharedsoon, words.sharedsoon), shared: text(a.words?.shared, words.shared), set: text(a.words?.set, words.set) },
  }
}

/**
 * Voices that speak on this device. Some browsers also list voices that send
 * the words to a service, and those are never used.
 */
const localVoice = (english: boolean) => typeof speechSynthesis === "undefined" ? undefined : pickVoice(speechSynthesis.getVoices(), english)

/** The device's first choice among its own voices, and for English words an English one if there is any. */
export function pickVoice<V extends Pick<SpeechSynthesisVoice, "localService" | "default" | "lang">>(voices: readonly V[], english: boolean): V | undefined {
  const own = voices.filter(v => v.localService)
  const fit = english ? own.filter(v => /^en\b/i.test(v.lang)) : []
  const from = fit.length ? fit : own
  return from.find(v => v.default) ?? from[0]
}

export const canSpeak = () => localVoice(false) !== undefined

/** Whether the words are still the ones the page starts with, which are English. */
export const isFirstWording = (words: Announce["words"]) => KINDS.every(([k]) => words[k] === "" || words[k] === DEFAULT_ANNOUNCE.words[k])

/** Say `words` aloud. False when this device has no voice of its own. */
export function speak(words: string, english: boolean): boolean {
  const voice = localVoice(english)
  if (!voice) return false
  const u = new SpeechSynthesisUtterance(words)
  u.voice = voice
  u.lang = voice.lang
  speechSynthesis.speak(u)
  return true
}
