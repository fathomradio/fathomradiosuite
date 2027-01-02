// A CW message that follows the call while the operator finishes or corrects
// it. Only typing in the entry line changes a message, never a click on a spot
// or the next contact, and only the message that was sent for that very call.

import type { MessagePhase } from "./bus.ts"
import type { Filled } from "./messages.ts"

/** Rubbing out letters is mostly the first half of a correction. */
export const RUB_OUT_MS = 400

export type Change = { id: string; radio: string; text: string; waitMs: number }
export type Word = { requestId: string; phase: MessagePhase; note: string; text?: string }

export class CallFollower {
  private on: { id: string; radio: string; call: string; fill: (call: string) => Filled; asked: string; going: string; calls: Map<string, string> } | null = null

  /** Follow the message `id`, which went out for `call`. */
  start(id: string, radio: string, call: string, text: string, fill: (call: string) => Filled) {
    call = call.trim()
    this.on = call ? { id, radio, call, fill, asked: text, going: text, calls: new Map([[text, call]]) } : null
  }

  stop() {
    this.on = null
  }

  /** The operator typed `now` over `before` in the call field. What to ask for, and after how long without more typing. */
  typed(radio: string, before: string, now: string): Change | null {
    const on = this.on
    if (!on) return null
    if (on.radio !== radio || on.call !== before.trim() || !now.trim()) {
      this.stop()
      return null
    }
    on.call = now.trim()
    const filled = on.fill(on.call)
    if ("problem" in filled || filled.text === on.asked) return null
    on.calls.set(filled.text, on.call)
    return { id: on.id, radio, text: filled.text, waitMs: before.trim().startsWith(on.call) ? RUB_OUT_MS : 0 }
  }

  /** The change went to the station. */
  asked(change: Change) {
    if (this.on?.id === change.id) this.on.asked = change.text
  }

  /** What the sender said about it: the call that goes out now, or why it stays. */
  heard(word: Word | null | undefined): { radio: string; call: string; text: string; why: string } | null {
    const on = this.on
    if (!on || word?.requestId !== on.id) return null
    if (word.phase !== "sending") this.stop()
    const text = word.text ?? ""
    const why = word.phase === "sending" ? word.note : ""
    if (!text || (text === on.going && !why)) return null
    on.going = on.asked = text
    return { radio: on.radio, call: on.calls.get(text) ?? "", text, why }
  }
}
