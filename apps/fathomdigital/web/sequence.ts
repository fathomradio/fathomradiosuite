// One press that carries a contact in FT8 or FT4 through, and a CQ that
// repeats while the operator sits there. Both are off at every start.
//
// It follows one station, the one that the operator picked, and it never
// picks one. Each message goes out only after the one before it ended and the
// other station's period was read. Silence, trouble, and any sign that the
// operator does something else end it.

import type { Message, Turn } from "./api.ts"
import { PERIOD } from "./settings.ts"

/** How often one message goes out without an answer. */
export const MOST_TRIES = 5
/** No contact takes more messages than this. */
export const MOST_MESSAGES = 12
/** CQs without a press of the operator. Ten minutes in FT8. */
export const MOST_CQS = 20

/** What to send next. `to` is empty for a CQ. */
export type Say = { to: string; text: string; turn: Turn }
/** What to do now. */
export type Move =
  | { kind: "say"; say: Say }
  /** Answer this message of the station that is worked. */
  | { kind: "answer"; text: string; snrDb: number; turn: Turn }
  /** The contact is over and may be logged. */
  | { kind: "done"; call: string }
  /** `goOn`: only this contact failed, so a CQ that was repeated may go on. */
  | { kind: "ended"; why: string; goOn: boolean }
  /** Stations answered the CQ. The operator picks one. */
  | { kind: "pick"; calls: string[] }

const bare = (word: string) => word.replace(/^<|>$/g, "").toUpperCase()

/** Who says what to whom, or null for a CQ or free text. */
export function readMessage(text: string): { to: string; from: string; rest: string[] } | null {
  const words = text.trim().split(/\s+/).map(bare)
  // `K1ABC RR73; K1ABD <K1ABE> -08`: the second contact begins.
  if (words.length === 5 && words[1] === "RR73;") return { to: words[2]!, from: words[3]!, rest: [words[4]!] }
  if (words[0] === "TU;") words.shift()
  const [to, from, ...rest] = words
  const call = (word: string | undefined) => !!word && word.length > 2 && /\d/.test(word) && /[A-Z]/.test(word)
  return to !== "CQ" && call(to) && call(from) ? { to: to!, from: from!, rest } : null
}

/** The end of a contact: nothing has to follow. */
const isLast = (text: string) => /(^|\s)(RR73|RRR|73)$/.test(text.trim())

type State =
  | { at: "off" }
  /** A message waits for its period or is on the air. */
  | { at: "sending"; say: Say }
  /** It went out in period `sent`. */
  | { at: "listening"; say: Say; sent: number; since: number }
  /** The next text is being written. */
  | { at: "writing"; since: number }

export class Sequence {
  private state: State = { at: "off" }
  private readonly mode: string
  private readonly me: string
  /** How often the same text went out, and all texts of this contact. */
  private tries = 0
  private messages = 0
  private cqs = 0
  /** When the message under way starts, in UTC. */
  private startsMs: number | null = null

  constructor(mode: string, me: string) {
    this.mode = mode
    this.me = bare(me.trim())
  }

  get on(): boolean {
    return this.state.at !== "off"
  }

  /** The station that is worked, or null. */
  get with(): string | null {
    return (this.state.at === "sending" || this.state.at === "listening") && this.state.say.to ? bare(this.state.say.to) : null
  }

  get sending(): boolean {
    return this.state.at === "sending"
  }

  /** The periods that our messages went out in so far, or null. */
  get turn(): "even" | "odd" | null {
    return this.state.at === "listening" ? (this.state.sent % 2 ? "odd" : "even") : null
  }

  /** What goes out again, or did last. */
  get saying(): Say | null {
    return this.state.at === "sending" || this.state.at === "listening" ? this.state.say : null
  }

  /** What it does, in words. Empty when it does nothing. */
  words(): string {
    const say = this.saying
    if (!say) return ""
    if (!say.to) return `Calling CQ, ${this.cqs} of at most ${MOST_CQS}`
    return `Working ${bare(say.to)}${this.tries > 1 ? `, try ${this.tries} of ${MOST_TRIES}` : ""}`
  }

  stop(): void {
    this.state = { at: "off" }
  }

  /** The operator pressed: this goes out first. CQs count from here. */
  press(say: Say): Move {
    this.messages = 0
    this.cqs = 0
    return this.go(say)
  }

  /** The CQ goes on after a contact, without a new count. */
  again(cq: Say): Move {
    this.messages = 0
    return this.cqs >= MOST_CQS ? this.end(`${MOST_CQS} CQs went out without a press`) : this.go(cq)
  }

  /** The answer that {@link period} asked for. */
  say(say: Say): Move {
    return this.go(say)
  }

  /** The app of this computer says when the message starts. `clockMs` is what its clock lacks. */
  waiting(startsAtMs: number, clockMs: number): void {
    this.startsMs = startsAtMs + clockMs
  }

  /** It ended. Without a clean end there is never another. */
  sent(whole: boolean, now: number): Move | null {
    if (this.state.at !== "sending") return null
    const { say } = this.state
    if (!whole || this.startsMs === null) return this.end("")
    this.state = { at: "listening", say, sent: Math.floor(this.startsMs / PERIOD[this.mode]!.ms), since: now }
    return null
  }

  /** What was read in a period that began at `startMs`. `early` is a first look, and the whole follows. */
  period(startMs: number, messages: readonly Pick<Message, "text" | "snr_db">[], early: boolean, now: number): Move | null {
    if (this.state.at !== "listening") return null
    const { say, sent } = this.state
    const number = Math.round(startMs / PERIOD[this.mode]!.ms)
    // Their periods come between ours. One from before the message says nothing about it.
    if (number <= sent || (number - sent) % 2 === 0) return null
    const turn: Turn = sent % 2 ? "odd" : "even"
    const read = messages.flatMap((m) => {
      const said = readMessage(m.text)
      return said ? [{ ...said, text: m.text, snrDb: m.snr_db }] : []
    })
    if (!say.to) {
      const calls = [...new Set(read.filter((m) => m.to === this.me).map((m) => m.from))]
      if (calls.length) {
        this.stop()
        return { kind: "pick", calls }
      }
      if (early) return null
      if (this.cqs >= MOST_CQS) return this.end(`${MOST_CQS} CQs went out without a press`)
      return this.go({ ...say, turn })
    }
    const other = bare(say.to)
    const theirs = read.filter((m) => m.from === other)
    const mine = theirs.findLast((m) => m.to === this.me)
    if (mine) {
      if (mine.rest.length === 1 && mine.rest[0] === "73") return this.done(other)
      // Their RR73 came after our last word.
      if (isLast(mine.text) && /(^|\s)73$/.test(say.text)) return this.done(other)
      if (this.messages >= MOST_MESSAGES) return this.end(`${MOST_MESSAGES} messages went to ${other}, and the contact is not complete`, true)
      this.state = { at: "writing", since: now }
      return { kind: "answer", text: mine.text, snrDb: mine.snrDb, turn }
    }
    if (early) return null
    // Nothing more from them: they have it.
    if (isLast(say.text)) return this.done(other)
    if (theirs.length) return this.end(`${other} works another station`, true)
    if (this.tries >= MOST_TRIES) return this.end(`${other} did not answer ${MOST_TRIES} times`, true)
    return this.go({ ...say, turn })
  }

  /** Nothing happens any more. Call it now and then. */
  tick(now: number): Move | null {
    const { ms } = PERIOD[this.mode]!
    if (this.state.at === "listening" && now - this.state.since > 3 * ms) return this.end("nothing was read since the last message")
    if (this.state.at === "writing" && now - this.state.since > ms) return this.end("the next message was not written")
    return null
  }

  private go(say: Say): Move {
    const before = this.saying
    this.tries = before && before.text === say.text ? this.tries + 1 : 1
    this.messages += 1
    if (!say.to) this.cqs += 1
    this.startsMs = null
    this.state = { at: "sending", say }
    return { kind: "say", say }
  }

  private done(call: string): Move {
    this.stop()
    return { kind: "done", call }
  }

  private end(why: string, goOn = false): Move {
    this.stop()
    return { kind: "ended", why, goOn }
  }
}

/**
 * The exchange for `call`: what it was sent already, or the next serial number.
 * The logger's number moves on only when the contact is logged, so a number
 * that a finished contact had is not given again.
 */
export function nextExchange(call: string, given: { call: string; exchange: string; done: boolean } | null, logger: string): string {
  const now = logger.trim().toUpperCase()
  if (!given) return now
  if (given.call === call) return given.exchange
  const number = /^(\d+)(.*)$/s
  const [was, next] = [number.exec(given.exchange), number.exec(now)]
  if (!given.done || !was || !next || Number(next[1]) > Number(was[1])) return now
  return String(Number(was[1]) + 1).padStart(next[1]!.length, "0") + next[2]!
}
