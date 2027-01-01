// Made-up stations to practise a contest with, on the real entry line. Nothing
// here reaches a station, a radio, the logbook or a network. The calls are
// made up as they are needed, and a real station may have one of them.
//
// The band only says what is to be heard. practice-sound.ts plays it.

import type { ContestSetup, ExchangePart } from "./api.ts"
import type { EntryFields } from "./entry.ts"
import { kindOf, letterMs, spokenMs } from "./practice-modes.ts"

const MORSE: Record<string, string> = {
  A: ".-", B: "-...", C: "-.-.", D: "-..", E: ".", F: "..-.", G: "--.", H: "....", I: "..", J: ".---", K: "-.-", L: ".-..", M: "--",
  N: "-.", O: "---", P: ".--.", Q: "--.-", R: ".-.", S: "...", T: "-", U: "..-", V: "...-", W: ".--", X: "-..-", Y: "-.--", Z: "--..",
  0: "-----", 1: ".----", 2: "..---", 3: "...--", 4: "....-", 5: ".....", 6: "-....", 7: "--...", 8: "---..", 9: "----.",
  "?": "..--..", "/": "-..-.", ".": ".-.-.-", ",": "--..--", "=": "-...-",
}

/** When the key is down in `text`, in ms from its start, and how long it lasts. */
export function keying(text: string, wpm: number): { down: [number, number][]; ms: number } {
  const dit = 1200 / wpm
  const down: [number, number][] = []
  let at = 0
  for (const word of text.toUpperCase().split(/\s+/).filter(Boolean)) {
    if (at) at += 4 * dit
    for (const letter of word) {
      const code = MORSE[letter]
      if (!code) continue
      for (const mark of code) {
        const long = mark === "-" ? 3 * dit : dit
        down.push([at, at + long])
        at += long + dit
      }
      at += 2 * dit
    }
  }
  return { down, ms: down.length ? down.at(-1)![1] : 0 }
}

/** How many letters of `text` are out or have begun, `ms` after its start. The one that sounds is finished in any case. */
export function begun(text: string, wpm: number, ms: number): number {
  for (let n = text.length; n > 0; n--) {
    // Any letter in its place starts when that one does.
    if (text[n - 1] !== " " && keying(`${text.slice(0, n - 1)}E`, wpm).down.at(-1)![0] <= ms) return n
  }
  return 0
}

/** How long `text` takes, in ms. `speed` is WPM in Morse and the rate of a voice on phone. */
export function lasts(mode: string, text: string, speed: number): number {
  const kind = kindOf(mode)
  return kind === "cw" ? keying(text, speed).ms : kind === "phone" ? spokenMs(text, speed) : text.length * letterMs(mode, text)
}

/** Something to hear: the operator's own sending, or a station. */
export type Heard = { from: "me" | string; text: string; mode: string; /** WPM in Morse, and the rate of a voice on phone. */ speed: number; /** From the operator's pitch. */ offsetHz: number; /** 0 to 1. */ level: number; /** From now, in ms. Below zero for a message that goes on with another end. */ inMs: number }

export type PracticeWay = "run" | "search"
export type PracticeSettings = {
  /** Whether stations answer a CQ, or call CQ themselves. */
  way: PracticeWay
  /** As on the entry line, such as `CW`, `SSB` or `RTTY`. */
  mode: string
  wpm: number
  /** How fast the voices on phone talk. 1 is their own speed. */
  talk: number
  /** The most that call at once. */
  callers: number
  /** 0 to 1. */
  noise: number
}
export const PRACTICE_START: PracticeSettings = { way: "run", mode: "CW", wpm: 24, talk: 1.2, callers: 2, noise: 0.3 }

/** What a logged contact was, beside what was sent. */
export type Marked = { call: string; exchange: string; loggedCall: string; loggedExchange: string; right: boolean; wrong: "call" | "exchange" | null }

type Dice = () => number
const pick = <T,>(dice: Dice, list: readonly T[]): T => list[Math.min(list.length - 1, Math.floor(dice() * list.length))]!

const LETTERS = "ABCDEFGHIJKLMNOPQRSTUVWXYZ"
/** For each US call district: the zones, a grid square, some sections and some states. */
const DISTRICTS: Record<string, { zone: number; itu: number; grid: string; sections: string[]; states: string[] }> = {
  1: { zone: 5, itu: 8, grid: "FN42", sections: ["CT", "EMA", "ME", "NH"], states: ["CT", "MA", "ME", "NH"] },
  2: { zone: 5, itu: 8, grid: "FN20", sections: ["NLI", "NNJ", "WNY", "ENY"], states: ["NY", "NJ"] },
  3: { zone: 5, itu: 8, grid: "FN10", sections: ["EPA", "WPA", "MDC"], states: ["PA", "MD", "DE"] },
  4: { zone: 5, itu: 8, grid: "EM84", sections: ["GA", "NC", "VA", "TN"], states: ["GA", "NC", "VA", "TN"] },
  5: { zone: 4, itu: 7, grid: "EM12", sections: ["NTX", "STX", "LA", "OK"], states: ["TX", "LA", "OK"] },
  6: { zone: 3, itu: 6, grid: "DM04", sections: ["LAX", "SV", "SDG", "SCV"], states: ["CA"] },
  7: { zone: 3, itu: 6, grid: "CN87", sections: ["WWA", "AZ", "OR", "UT"], states: ["WA", "AZ", "OR", "UT"] },
  8: { zone: 4, itu: 7, grid: "EN81", sections: ["OH", "MI", "WV"], states: ["OH", "MI", "WV"] },
  9: { zone: 4, itu: 7, grid: "EN52", sections: ["IL", "IN", "WI"], states: ["IL", "IN", "WI"] },
  0: { zone: 4, itu: 7, grid: "EN34", sections: ["CO", "IA", "MN", "MO"], states: ["CO", "IA", "MN", "MO"] },
}
const ABROAD: { prefix: string; zone: number; itu: number; grid: string }[] = [
  { prefix: "DL", zone: 14, itu: 28, grid: "JO62" },
  { prefix: "G", zone: 14, itu: 27, grid: "IO91" },
  { prefix: "F", zone: 14, itu: 27, grid: "JN18" },
  { prefix: "EA", zone: 14, itu: 37, grid: "IN80" },
  { prefix: "I", zone: 15, itu: 28, grid: "JN61" },
  { prefix: "OH", zone: 15, itu: 18, grid: "KP20" },
  { prefix: "JA", zone: 25, itu: 45, grid: "PM95" },
  { prefix: "PY", zone: 11, itu: 15, grid: "GG66" },
  { prefix: "ZL", zone: 32, itu: 60, grid: "RE78" },
  { prefix: "VK", zone: 30, itu: 59, grid: "QF56" },
  { prefix: "ZS", zone: 38, itu: 57, grid: "KG33" },
]
export const NAMES = ["ALEX", "ANN", "AVERY", "BOB", "CHRIS", "DAVE", "ED", "JIM", "JO", "KIM", "LEE", "MIKE", "PAT", "ROBIN", "SAM", "TOM"]

type Home = { call: string; zone: number; itu: number; grid: string; section: string; place: string }

/** A made-up station, most often from the United States. */
export function madeUp(dice: Dice): Home {
  const suffix = (long: number) => Array.from({ length: long }, () => pick(dice, [...LETTERS])).join("")
  if (dice() < 0.3) {
    const { prefix, zone, itu, grid } = pick(dice, ABROAD)
    return { call: `${prefix}${Math.floor(dice() * 10)}${suffix(dice() < 0.3 ? 2 : 3)}`, zone, itu, grid, section: "DX", place: "DX" }
  }
  const digit = String(Math.floor(dice() * 10))
  const { zone, itu, grid, sections, states } = DISTRICTS[digit]!
  const prefix = pick(dice, ["K", "N", "W"]) + (dice() < 0.4 ? pick(dice, [..."ABCDEFG"]) : "")
  return { call: `${prefix}${digit}${suffix(prefix.length === 2 ? 2 : pick(dice, [2, 3]))}`, zone, itu, grid, section: pick(dice, sections), place: pick(dice, states) }
}

/** What a station from there sends in this contest, without the report. */
export function exchangeOf(home: Home, contest: ContestSetup | null, dice: Dice): string {
  const parts = contest?.definition?.parts ?? []
  const number = () => String(1 + Math.floor(dice() ** 2 * 1500)).padStart(3, "0")
  if (!parts.length) return number()
  const abroad = home.place === "DX"
  const words = (part: ExchangePart): string => {
    const taken = (part.also ?? []).includes("DX")
    switch (part.kind) {
      case "class": return `${1 + Math.floor(dice() ** 2 * 8)}${pick(dice, [...(part.letters || "A")])}`
      case "section": return !abroad || taken ? home.section : part.optional ? "" : pick(dice, DISTRICTS[1]!.sections)
      case "zone": return String(home.zone).padStart(2, "0")
      case "itu": return String(home.itu)
      case "grid": return home.grid
      case "coordinates": return `${10 + Math.floor(dice() * 55)}N${10 + Math.floor(dice() * 140)}O`
      case "power": return pick(dice, ["100", "KW", "5"])
      case "serial": return number()
      case "precedence": return pick(dice, [...(part.letters || "A")])
      case "check": return String(Math.floor(dice() * 100)).padStart(2, "0")
      case "name": return pick(dice, NAMES)
      case "location": return home.place
      case "word": return pick(dice, NAMES)
      case "list": {
        if (!abroad && part.list?.some((name) => name.startsWith("states"))) return home.place
        if (abroad && part.optional) return ""
        if (abroad && part.or?.length) return words(part.or[0]!)
        const own = (part.list ?? []).flatMap((name) => contest?.definition?.lists?.[name] ?? []).map((word) => word.split("=")[0]!)
        if (!own.length && part.or?.length) return words(part.or[0]!)
        return abroad && own.includes("DX") ? "DX" : own.length ? pick(dice, own) : home.place
      }
    }
  }
  return parts.map(words).filter(Boolean).join(" ")
}

/** The same exchange however its numbers are written: `5` is `005`, and `T` and `N` in a number are 0 and 9. */
export function sameExchange(sent: string, typed: string): boolean {
  const words = (text: string) => text.trim().toUpperCase().split(/\s+/)
  const [a, b] = [words(sent), words(typed)]
  return a.length === b.length && a.every((word, n) => {
    if (!/^\d+$/.test(word)) return word === b[n]
    const number = b[n]!.replaceAll("T", "0").replaceAll("O", "0").replaceAll("N", "9")
    return /^\d+$/.test(number) && Number(number) === Number(word)
  })
}

/** How many letters differ, at most. */
function apart(a: string, b: string): number {
  let row = Array.from({ length: b.length + 1 }, (_, n) => n)
  for (let i = 1; i <= a.length; i++) {
    const next = [i]
    for (let j = 1; j <= b.length; j++) next[j] = Math.min(row[j]! + 1, next[j - 1]! + 1, row[j - 1]! + (a[i - 1] === b[j - 1] ? 0 : 1))
    row = next
  }
  return row[b.length]!
}

const tidy = (text: string) => text.trim().toUpperCase().replace(/\s+/g, " ")

type Station = Home & { exchange: string; /** Beside the speed that is set. */ pace: number; offsetHz: number; level: number; /** How often it still calls or repeats by itself. */ patience: number }
type Own = { id: string; text: string; speed: number; from: number; endsAt: number }
/** What became of a message. After a change `text` is what goes out, and `note` why it was not taken. */
export type Told = (id: string, phase: "sending" | "sent" | "stopped", note?: string, text?: string) => void

export class PracticeBand {
  settings: PracticeSettings
  /** Newest last. */
  readonly marked: Marked[] = []
  private readonly myCall: string
  /** Decides what the stations send. */
  contest: ContestSetup | null
  private readonly dice: Dice
  private readonly hear: (sounds: Heard[]) => void
  private readonly told: Told
  /** Whether something is still to be heard, where that cannot be told from the text. */
  private readonly sounding: () => boolean
  private own: Own | null = null
  private sent = 0
  /** Those who call, or in search the one who calls CQ. */
  private there: Station[] = []
  /** The one the contact is with. */
  private with: Station | null = null
  /** When something is said if the operator says nothing. */
  private nextAt: number | null = null
  private worked: Station[] = []

  constructor(o: { myCall: string; contest: ContestSetup | null; settings?: PracticeSettings; dice?: Dice; hear: (sounds: Heard[]) => void; told: Told; sounding?: () => boolean }) {
    this.myCall = o.myCall.trim().toUpperCase()
    this.contest = o.contest
    this.settings = o.settings ?? PRACTICE_START
    this.dice = o.dice ?? Math.random
    this.hear = o.hear
    this.told = o.told
    this.sounding = o.sounding ?? (() => false)
  }

  /** The calls to be heard now, for tests. */
  get calls(): string[] {
    return this.there.map((s) => s.call)
  }

  /** Another mode, with other stations. */
  turnTo(mode: string, now: number): void {
    this.stop()
    this.settings = { ...this.settings, mode }
    this.begin(this.settings.way, now)
  }

  /** Start over with nobody there, or in search with one that calls CQ. */
  begin(way: PracticeWay, now: number): void {
    this.settings = { ...this.settings, way }
    this.there = []
    this.with = null
    this.nextAt = way === "search" ? now + 500 : null
  }

  /** The operator sends. What it answers comes when the sending is over. */
  send(text: string, wpm: number | null, now: number): string {
    if (this.own) this.told(this.own.id, "stopped")
    const { mode, talk } = this.settings
    const speed = kindOf(mode) === "cw" ? (wpm ?? this.settings.wpm) : talk
    const id = `practice-${++this.sent}`
    const whole = tidy(text)
    this.own = { id, text: whole, speed, from: now, endsAt: now + lasts(mode, whole, speed) }
    this.nextAt = null
    this.hear([{ from: "me", text: whole, mode, speed, offsetHz: 0, level: 0.5, inMs: 0 }])
    this.told(id, "sending")
    return id
  }

  /** Give the message on the air another end, as a sender of the suite does. False when it is not on the air. */
  change(id: string, text: string, now: number): boolean {
    const own = this.own
    if (own?.id !== id) return false
    const next = tidy(text)
    const { mode } = this.settings
    const kind = kindOf(mode)
    // What a voice was told to say cannot be changed.
    const out = kind === "cw" ? begun(own.text, own.speed, now - own.from) : kind === "text" ? Math.floor((now - own.from) / letterMs(mode, own.text)) + 1 : own.text.length
    if (next.startsWith(own.text.slice(0, out))) {
      this.own = { ...own, text: next, endsAt: own.from + lasts(mode, next, own.speed) }
      this.hear([{ from: "me", text: next, mode, speed: own.speed, offsetHz: 0, level: 0.5, inMs: own.from - now }])
      this.told(id, "sending", "", next)
    } else {
      this.told(id, "sending", "that part has been sent", own.text)
    }
    return true
  }

  /** False when nothing was being sent. */
  stop(): boolean {
    if (!this.own) return false
    this.told(this.own.id, "stopped")
    this.own = null
    this.nextAt = null
    return true
  }

  tick(now: number): void {
    if (this.own) {
      const { from, endsAt } = this.own
      // A voice may take longer than thought, and one that hangs is not waited for.
      if (now < endsAt || (this.sounding() && now < endsAt + 5000 + (endsAt - from))) return
      const { id, text } = this.own
      this.own = null
      this.told(id, "sent")
      if (this.settings.way === "run") this.answerRun(text, now)
      else this.answerSearch(text, now)
      return
    }
    if (this.nextAt === null || now < this.nextAt || (this.sounding() && now < this.nextAt + 15_000)) return
    this.nextAt = null
    if (this.settings.way === "search") return this.with ? this.repeat(now) : this.callCq(now)
    if (this.with) return this.repeat(now)
    this.there = this.there.filter((s) => --s.patience > 0)
    this.pileUp(this.there, now)
  }

  /** A contact goes into the practice log. */
  logged(line: Pick<EntryFields, "call" | "exchangeRcvd">): Marked | null {
    const loggedCall = line.call.trim().toUpperCase()
    // The one it is with, or whoever was called something like that.
    const near = [...this.there].sort((a, b) => apart(a.call, loggedCall) - apart(b.call, loggedCall))[0]
    const station = this.with ?? near
    if (!station) return null
    const call = station.call === loggedCall
    const exchange = sameExchange(station.exchange, line.exchangeRcvd)
    const marked: Marked = { call: station.call, exchange: station.exchange, loggedCall, loggedExchange: line.exchangeRcvd.trim(), right: call && exchange, wrong: !call ? "call" : !exchange ? "exchange" : null }
    this.marked.push(marked)
    this.worked.push(station)
    // Only one contact with it, whoever it was logged as.
    if (this.settings.way === "run") this.there = this.there.filter((s) => s !== station)
    return marked
  }

  private station(): Station {
    // Now and then someone calls again who is in the log.
    const again = this.worked.length > 5 && this.dice() < 0.05 ? pick(this.dice, this.worked) : null
    let home: Home = again ?? madeUp(this.dice)
    while (!again && (home.call === this.myCall || this.there.some((s) => s.call === home.call))) home = madeUp(this.dice)
    return {
      ...home,
      exchange: again?.exchange ?? exchangeOf(home, this.contest, this.dice),
      pace: 0.85 + 0.3 * this.dice(),
      offsetHz: Math.round(300 * (this.dice() - 0.5)),
      level: 0.15 + 0.6 * this.dice(),
      patience: 3,
    }
  }

  /** `station` says it, and when nobody answers something follows after `wait` ms. */
  private say(station: Station, text: string, now: number, inMs: number, wait: number): void {
    const { mode, wpm, talk } = this.settings
    const speed = kindOf(mode) === "cw" ? Math.max(10, Math.round(wpm * station.pace)) : talk * station.pace
    this.hear([{ from: station.call, text, mode, speed, offsetHz: station.offsetHz, level: station.level, inMs }])
    this.nextAt = Math.max(this.nextAt ?? 0, now + inMs + lasts(mode, text, speed) + wait)
  }

  private pileUp(callers: Station[], now: number): void {
    for (const s of callers) this.say(s, this.dice() < 0.2 ? `${s.call} ${s.call}` : s.call, now, 100 + 600 * this.dice(), 3000 + 2000 * this.dice())
  }

  private report(): string {
    const kind = kindOf(this.settings.mode)
    return this.contest?.definition?.report === false ? "" : kind === "cw" ? "5NN " : kind === "phone" ? "59 " : "599 "
  }

  /** The exchange as it is sent, with numbers cut short at times. */
  private exchangeSent(s: Station): string {
    const cut = this.dice() < 0.4 && kindOf(this.settings.mode) === "cw"
    return this.report() + s.exchange.split(" ").map((word) => (cut && /^\d+$/.test(word) ? word.replaceAll("0", "T").replaceAll("9", "N") : word)).join(" ")
  }

  private repeat(now: number): void {
    const s = this.with!
    if (--s.patience <= 0) {
      this.with = null
      this.there = this.there.filter((other) => other !== s)
      if (this.settings.way === "search") this.nextAt = now + 1500
      else this.pileUp(this.there, now)
      return
    }
    this.say(s, this.exchangeSent(s), now, 200, 5000)
  }

  private answerRun(text: string, now: number): void {
    const words = text.split(/\s+/).filter(Boolean)
    const calling = /\b(CQ|QRZ|TEST)\b/.test(text)
    // A contact ends with thanks, or with the next CQ.
    const over = calling || words.includes("TU") || words.includes("73")
    const exact = this.there.find((s) => words.includes(s.call))
    if (exact && !calling && exact !== this.with) {
      this.with = exact
      exact.patience = 3
      return this.say(exact, words.length === 1 ? exact.call : this.exchangeSent(exact), now, 150 + 200 * this.dice(), 6000)
    }
    if (over) {
      if (this.with) this.there = this.there.filter((s) => s !== this.with)
      this.with = null
      const most = 1 + Math.floor(this.dice() * this.settings.callers)
      const fresh = calling && !this.there.length && this.dice() < 0.12 ? 0 : most - this.there.length
      for (let n = 0; n < fresh; n++) this.there.push(this.station())
      return this.pileUp(this.there, now)
    }
    if (this.with) {
      this.with.patience = 3
      return this.say(this.with, this.exchangeSent(this.with), now, 200, 6000)
    }
    // A part of a call, or one that was copied wrong.
    const part = words.map((w) => w.replaceAll("?", "")).find((w) => w.length >= 2 && !["AGN", "NR", "QRL"].includes(w))
    if (!part) return this.pileUp(this.there, now)
    const meant = this.there.filter((s) => s.call.includes(part))
    const called = meant.length ? meant : this.there.filter((s) => apart(s.call, part) <= 2).slice(0, 1)
    if (called.length) for (const s of called) this.say(s, `${s.call} ${s.call}`, now, 150 + 300 * this.dice(), 4000)
    else this.nextAt = now + 2500
  }

  private callCq(now: number): void {
    if (!this.there.length) this.there = [{ ...this.station(), offsetHz: Math.round(60 * (this.dice() - 0.5)) }]
    const s = this.there[0]!
    this.say(s, `CQ TEST ${s.call} ${s.call} TEST`, now, 100, 3000)
  }

  private answerSearch(text: string, now: number): void {
    const s = this.there[0]
    const words = text.split(/\s+/).filter(Boolean)
    if (!s) return void (this.nextAt = now + 500)
    if (this.with) {
      if (/\?|\bAGN\b|\bNR\b/.test(text) || words.every((w) => w === this.myCall)) return this.say(s, this.exchangeSent(s), now, 200, 6000)
      // It has the exchange. The next one is like tuning on.
      this.with = null
      this.there = []
      this.nextAt = null
      return this.say(s, `TU ${s.call} TEST`, now, 200, 2500)
    }
    if (words.includes(this.myCall) && !/\bCQ\b/.test(text)) {
      this.with = s
      s.patience = 3
      return this.say(s, `${this.myCall} ${this.exchangeSent(s)}`, now, 200, 6000)
    }
    if (text.includes("?")) return this.say(s, `${s.call} ${s.call}`, now, 200, 3000)
    this.nextAt = now + 1500
  }
}

/** `12 logged, 10 right`, and what the last mistake was. */
export function practiceLine(marked: readonly Marked[]): string {
  const right = marked.filter((m) => m.right).length
  const last = marked.at(-1)
  const mistake = !last || last.right ? "" : last.wrong === "call" ? `. The last was ${last.call}, not ${last.loggedCall}` : `. The last sent ${last.exchange}, not ${last.loggedExchange || "nothing"}`
  return `${marked.length} logged, ${right} right${mistake}`
}
