// Contest mode: what Enter does next, and a CQ that repeats while the
// operator sits there. It is off at every start and never saved.
//
// One key press works one step of a contact. Nothing here picks a station,
// answers one, tunes or logs by itself. The only thing sent without a press
// is the same CQ again, in a run that a press started, and any sign of the
// operator or of trouble ends that run.

import type { MessagePhase } from "./api.ts"
import type { MessageSet } from "./messages.ts"

/** Calling CQ, or answering the CQ of others. */
export type Style = "run" | "search"
export type ContestMode = Style | "off"

/** A CQ run falls silent after this many without a key press. */
export const MOST_CQS = 30
/** The app that sends must say that it began within this time. */
export const NO_WORD_MS = 5_000
/** No message lasts longer than this. */
export const TOO_LONG_MS = 90_000
/** Listening between two CQs, in seconds. */
export const PAUSE = { least: 1, most: 15, usual: 3 } as const
/** The dial may wander this far, for instance to zero in a caller. */
export const SAME_SPOT_HZ = 100

export type Step = {
  /** The key to send, or none. */
  key: string | null
  /** Save the contact first, and send only when that worked. */
  log: boolean
}

/**
 * What Enter does. `told` is the call that already got the first message of
 * this contact: the exchange in a run, my call when searching.
 */
export function nextStep(style: Style, call: string, exchangeRcvd: string, told: string | null): Step {
  if (!call.trim()) return { key: style === "run" ? "F1" : null, log: false }
  if (told === null) return { key: style === "run" ? "F2" : "F4", log: false }
  if (exchangeRcvd.trim()) return { key: style === "run" ? "F3" : "F2", log: true }
  // Theirs was not copied. When their call was put right, they need mine again.
  if (style === "run") return { key: told === call.trim() ? "F8" : "F2", log: false }
  return { key: "F4", log: false }
}

/** What Enter does next, in words for the entry line. */
export function stepWords(step: Step, set: MessageSet, style: Style, repeats: boolean): string {
  if (!step.key) return "Enter: type the call you hear"
  const label = keysOf(set, style).find((k) => k.key === step.key)?.label || step.key
  return `Enter: ${step.key} ${label}${step.log ? " and log" : ""}${step.key === "F1" && repeats ? ", again until you type" : ""}`
}

/** The messages of a style. */
export function keysOf(set: MessageSet, style: Style | "off") {
  return style === "search" ? set.search : set.keys
}

/** The text that ends a contact, with the call first when it was put right since the exchange. */
export function closing(text: string, call: string, told: string | null): string {
  return told && told !== call.trim() && !text.includes("{CALL}") ? `{CALL} ${text}` : text
}

export type Heard = { requestId: string; phase: MessagePhase; note: string } | null | undefined

type RunState =
  | { at: "off" }
  /** Waiting for the end of a message. `heard` once it is on the air. */
  | { at: "sending"; id: string; since: number; heard: boolean }
  | { at: "listening"; until: number }
  /** Asked for the next CQ, whose request has no id yet. */
  | { at: "asking"; since: number }

/** One run of CQs. It says when the next is due and why it ended. */
export class CqRun {
  private state: RunState = { at: "off" }
  private sent = 0
  private pauseMs: number

  constructor(pauseSeconds: number) {
    this.pauseMs = pauseSeconds * 1_000
  }

  get on(): boolean {
    return this.state.at !== "off"
  }

  /** The seconds until the next CQ, or null when none is counting down. */
  left(now: number): number | null {
    return this.state.at === "listening" ? Math.max(0, Math.ceil((this.state.until - now) / 1_000)) : null
  }

  /** The operator's key press sent message `id`. CQs follow it. */
  start(id: string, now: number): void {
    this.sent = 0
    this.state = { at: "sending", id, since: now, heard: false }
  }

  /** The next CQ that {@link step} asked for went to the station as `id`. */
  went(id: string, now: number): void {
    if (this.state.at === "asking") this.state = { at: "sending", id, since: now, heard: false }
  }

  stop(): void {
    this.state = { at: "off" }
  }

  /**
   * Move on. `"cq"`: send one now. Any other text says why the run ended.
   * Without a clear end of the last message there is never another.
   */
  step(heard: Heard, now: number): "cq" | { ended: string } | null {
    const s = this.state
    const end = (ended: string) => {
      this.stop()
      return { ended }
    }
    if (s.at === "sending") {
      const word = heard?.requestId === s.id ? heard : null
      if (word?.phase === "refused") return end(word.note || "it was refused")
      if (word?.phase === "stopped") return end(word.note || "it was stopped")
      if (word?.phase === "sent") {
        if (++this.sent >= MOST_CQS) return end(`${MOST_CQS} went out with no key pressed`)
        this.state = { at: "listening", until: now + this.pauseMs }
        return null
      }
      if (word) s.heard = true
      if (!s.heard && now - s.since > NO_WORD_MS) return end("no app said that it sends. Is sending armed there?")
      if (now - s.since > TOO_LONG_MS) return end("nothing said that the last message ended")
      return null
    }
    if (s.at === "asking" && now - s.since > NO_WORD_MS) return end("the station did not take it")
    if (s.at === "listening" && now >= s.until) {
      // A page that slept, such as a closed laptop, must not wake up calling.
      if (now - s.until > NO_WORD_MS) return end("this computer was asleep")
      this.state = { at: "asking", since: now }
      return "cq"
    }
    return null
  }
}
