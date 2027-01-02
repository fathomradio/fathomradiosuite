// Words for the voice panel: how loud, which recordings belong to a contact,
// and what a written-down recording may say. A suggestion is only offered.

import type { VoiceSender } from "./bus.ts"

export type Level = { peakDb: number; meanDb: number; clipped: number }

export type VoiceProfile = { mic: string; gainDb: number; lowCutHz: number; highCutHz: number; presenceDb: number; voxDb: number; hangMs: number }
export const PLAIN_PROFILE: VoiceProfile = { mic: "", gainDb: 0, lowCutHz: 150, highCutHz: 3200, presenceDb: 0, voxDb: -30, hangMs: 600 }

export type VoiceEdit = {
  on: boolean
  /** The sound card the radio's receiver is on. */
  radio: string
  /** The card of the second radio's receiver, or empty. It is only played, never remembered. */
  second: string
  /** With two radios: each on its own ear, or the one of the line that is typed on in both. */
  ears: "own" | "typed"
  /** The operator's own speaker. */
  speaker: string
  /** Play the radio on the speaker as it comes. */
  monitor: boolean
  /** How much is remembered, 1 to 10. */
  minutes: number
  withContacts: boolean
  /** 0 keeps a recording until it is deleted. */
  keepDays: number
}

export type VoiceView = VoiceEdit & {
  reader: string | null
  model: string | null
  /** By operator call, with a hyphen for a slash. */
  profiles: Record<string, VoiceProfile>
  listening: boolean
  level: Level
  /** Seconds remembered. */
  past: number
  playing: { what: string; at: number; of: number } | null
  /** Seconds of microphone so far, or null while it is closed. */
  recording: number | null
  micLevel: Level
  /** Seconds of the last take, or null. */
  take: number | null
  clips: number
  folder: string
  /** Since when a whole contest is recorded, or null. */
  tapeSince: number | null
  tape: { running: boolean; seconds: number; breaks: number; folder: string }
  /** What to give the voice sender. */
  messages: string
  problem: string
}

export type Clip = {
  id: string
  atMs: number
  seconds: number
  freqHz: number | null
  mode: string
  call: string
  contact: number | null
  keep: boolean
  text: string
}

export type VoiceMessage = { name: string; seconds: number }
export type Play = { kind: "last"; seconds: number } | { kind: "clip"; id: string } | { kind: "take"; operator: string } | { kind: "message"; operator: string; name: string }

/** The part of the view the page may set. */
export const editOf = ({ on, radio, second, ears, speaker, monitor, minutes, withContacts, keepDays }: VoiceView): VoiceEdit => ({ on, radio, second, ears, speaker, monitor, minutes, withContacts, keepDays })

/** How an operator's profile and messages are named: `K1ABC-P` for `K1ABC/P`. */
export const operatorKey = (call: string) => call.trim().toUpperCase().replaceAll("/", "-")

/** What a phone key asks for: the operator's own recording when there is one. */
export const recordingFor = (name: string, operator: string, own: readonly VoiceMessage[]) =>
  own.some((m) => m.name === name) ? `${operatorKey(operator)}/${name}` : name

/** What the voice sender does, in words. Null while there is nothing to say. */
export function senderWords(s: VoiceSender): string | null {
  if (s.sending) return `Sending ${s.sending}`
  if (s.vox === "open") return "Your voice is on the air"
  if (s.vox === "armed" && s.byHand) return "The talk key is on. Hold it to talk"
  if (s.vox === "armed") return "Voice keying is on. Speaking puts the radio on the air"
  return null
}

/** What the voice sender started from this window does. */
export type SenderView = { running: boolean; /** What it said last, or why it does not run. */ said: string }
/** The sound cards it gets. Only `output` must be named. */
export type SenderCards = { output: string; mic: string; monitor: string }

const SENDER_KEY = "fathomlogger.sender"
/** The cards of last time. It never starts with them by itself. */
export function readSenderCards(store: Pick<Storage, "getItem">): { output: string; monitor: string } {
  try {
    const kept = JSON.parse(store.getItem(SENDER_KEY) ?? "null") as Partial<SenderCards> | null
    return { output: typeof kept?.output === "string" ? kept.output : "", monitor: typeof kept?.monitor === "string" ? kept.monitor : "" }
  } catch {
    return { output: "", monitor: "" }
  }
}
export const saveSenderCards = (store: Pick<Storage, "setItem">, { output, monitor }: { output: string; monitor: string }) => store.setItem(SENDER_KEY, JSON.stringify({ output, monitor }))

/** The command that starts the voice sender for these messages. */
export const senderCommand = (folder: string) => `fathom-voice --messages "${folder}" --output "RADIO CARD" --mic "MICROPHONE" --monitor "HEADPHONES" --send`

/** Whether a level is one to work with, in words. */
export function levelWords(l: Level): { ok: boolean; text: string } {
  if (l.clipped > 0) return { ok: false, text: "Too loud, and cut off. Turn it down" }
  if (l.peakDb <= -119) return { ok: false, text: "Silent" }
  if (l.peakDb < -40) return { ok: false, text: "Very quiet. Turn it up" }
  if (l.peakDb > -3) return { ok: false, text: "Close to too loud" }
  return { ok: true, text: "Good" }
}

/** How far a meter goes, from 0 to 1, over the top 60 dB. */
export const meter = (db: number) => Math.min(1, Math.max(0, (db + 60) / 60))

/** The recordings of a contact. Its number alone could be another contact's after a restore. */
export function clipsOf(clips: readonly Clip[], row: { id: number; date: string }): Clip[] {
  const day = Date.parse(`${row.date}T00:00:00Z`)
  return clips.filter((c) => c.contact === row.id && c.atMs > day - 86_400_000 && c.atMs < day + 2 * 86_400_000)
}

/** `2026-12-23 1412 · K1ABC · 14.25 SSB · 24 s`. */
export function clipLine(c: Clip): string {
  const at = new Date(c.atMs).toISOString()
  const where = [c.freqHz ? String(c.freqHz / 1e6) : "", c.mode].filter(Boolean).join(" ")
  return [`${at.slice(0, 10)} ${at.slice(11, 13)}${at.slice(14, 16)}`, c.call, where, `${Math.round(c.seconds)} s`].filter(Boolean).join(" · ")
}

/** How many seconds to keep for a contact that began at `startMs`. */
export function secondsSince(startMs: number | undefined, nowMs: number, minutes: number): number {
  // A little before the start, since the call came first.
  const since = startMs === undefined ? 60 : Math.ceil((nowMs - startMs) / 1000) + 15
  return Math.min(minutes * 60, Math.max(15, since))
}

const SPOKEN: Record<string, string> = {
  alpha: "A", alfa: "A", bravo: "B", charlie: "C", delta: "D", echo: "E", foxtrot: "F", golf: "G", hotel: "H", india: "I",
  juliet: "J", juliett: "J", kilo: "K", lima: "L", mike: "M", november: "N", oscar: "O", papa: "P", quebec: "Q", romeo: "R",
  sierra: "S", tango: "T", uniform: "U", victor: "V", whiskey: "W", whisky: "W", xray: "X", yankee: "Y", zulu: "Z",
  zero: "0", one: "1", two: "2", three: "3", four: "4", five: "5", six: "6", seven: "7", eight: "8", nine: "9", niner: "9",
  stroke: "/", slash: "/", portable: "/P",
}
const CALL = "(?:[A-Z]{1,2}|[A-Z][0-9]|[0-9][A-Z]{1,2})[0-9]{1,2}[A-Z]{1,4}(?:/[A-Z0-9]{1,3})?"

export type Heard = { calls: string[]; report: string | null; numbers: string[] }

/** Calls, a report and numbers a written-down recording may hold, for the operator to judge. */
export function heardIn(text: string): Heard {
  const calls: string[] = []
  const numbers: string[] = []
  let report: string | null = null
  const add = (list: string[], v: string) => list.includes(v) || list.push(v)
  // Whatever is not spelled out ends a run.
  const runs = text
    .replace(/x[- ]ray/gi, "xray")
    .split(/[.,;:!?]+/)
    .flatMap((part) => {
      const out = [""]
      for (const word of part.trim().split(/[\s-]+/)) {
        const spelled = SPOKEN[word.toLowerCase()] ?? (/^(?:[A-Z]|[0-9/]+|(?=.*[0-9])[A-Z0-9/]{2,10})$/.test(word) && word !== "I" && word !== "A" ? word : null)
        if (spelled === null) out.push("")
        // A call written as one word stands by itself.
        else if (word.length > 1 && spelled === word && /[A-Z]/.test(word)) out.push(word, "")
        else out[out.length - 1] += spelled
      }
      return out
    })
    .filter(Boolean)
  for (const run of runs) {
    if (/^[0-9]+$/.test(run)) {
      const [, told, rest] = /^(5[1-9])?([0-9]*)$/.exec(run)!
      if (told) report ??= told
      if (rest) add(numbers, rest)
      continue
    }
    // A call is often given twice in one breath.
    const unit = /^(.+?)\1+$/.exec(run)?.[1]
    if (unit && new RegExp(`^${CALL}$`).test(unit)) add(calls, unit)
    else for (const call of run.match(new RegExp(CALL, "g")) ?? []) add(calls, call)
  }
  return { calls, report, numbers }
}

/** What the contest recording does now, or null while it is off. */
export function tapeWords(view: Pick<VoiceView, "tapeSince" | "tape">): { text: string; ok: boolean } | null {
  if (view.tapeSince === null) return null
  const { running, seconds, breaks } = view.tape
  const long = `${Math.floor(seconds / 3600)}:${String(Math.floor(seconds / 60) % 60).padStart(2, "0")}`
  const broke = breaks ? `, broke off ${breaks === 1 ? "once" : `${breaks} times`}` : ""
  return running ? { text: `Recording the contest, ${long}${broke}`, ok: true } : { text: `The contest recording waits for sound from the radio${broke}`, ok: false }
}
