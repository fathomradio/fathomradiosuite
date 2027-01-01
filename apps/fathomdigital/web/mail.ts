// Words for APRS messages.

import type { Incoming, Mail, Outgoing } from "./api.ts"

export const MAX_TEXT = 67

export function outgoingLine(m: Outgoing): string {
  switch (m.state) {
    case "queued": return "Not sent yet"
    case "sending": return "Interrupted. It may have been transmitted"
    case "sent": return "Transmitted. No answer yet"
    case "acknowledged": return `Acknowledged by ${m.to}`
    case "expired": return "No acknowledgement. It may still have arrived"
    case "failed": return `Failed: ${m.why ?? "unknown"}`
  }
}

export const wantsAnswer = (m: Incoming) => m.id !== null && m.acknowledged === 0

export function incomingLine(m: Incoming): string {
  if (m.id === null) return "Does not ask for acknowledgement"
  return m.acknowledged ? "You acknowledged it" : "Not acknowledged"
}

/** Messages that still want something from the operator. */
export const newMail = (view: Mail) => view.inbox.filter(wantsAnswer).length

export const mailPath = (path: string) => path.toUpperCase().split(/[\s,]+/).filter(Boolean)

/** Why this text cannot be a message, or null. */
export function whyNotText(text: string): string | null {
  const t = text.trim()
  if (!t) return "Write a message first"
  if (t.length > MAX_TEXT) return `${t.length - MAX_TEXT} characters too long`
  return /[^ -z}]|\{/.test(t) ? "Plain characters only, without | ~ {" : null
}
