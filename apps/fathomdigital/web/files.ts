// Words for file transfers.

import type { Transfer } from "./api.ts"

export const isActive = (t: Transfer) => t.state === "calling" || t.state === "moving" || t.state === "checking"

export function stateLine(t: Transfer): string {
  switch (t.state) {
    case "calling": return "Waiting for the channel or an answer"
    case "moving": return "In progress"
    case "checking": return "All sent. Waiting for the other station to check it"
    case "verified": return t.direction === "send" ? "Delivered, and checked by the other station" : "Received and checked"
    case "unchecked": return t.direction === "send" ? "Delivered, not checked by the other station" : "Received, not checked"
    case "damaged": return "Damaged. Ask the other station to send it again"
    case "sent": return "Sent. Broadcasts are not confirmed"
    case "stopped": return `Stopped: ${t.why ?? "unknown"}${t.can_resume ? ". You can resume it" : ""}`
  }
}

/** Good news, a warning, or neither. */
export const tone = (t: Transfer) => (t.state === "verified" ? "good" : t.state === "damaged" || t.state === "stopped" ? "bad" : "plain")

export function sizeLine(bytes: number): string {
  if (bytes < 1000) return `${bytes} bytes`
  return bytes < 1e6 ? `${(bytes / 1000).toFixed(1)} kB` : `${(bytes / 1e6).toFixed(1)} MB`
}

export function aboutLine(t: Transfer): string {
  const peer = t.peer === "*" ? "everyone" : t.peer
  const size = t.size === null ? sizeLine(t.done) : isActive(t) || t.state === "stopped" ? `${sizeLine(t.done)} of ${sizeLine(t.size)}` : sizeLine(t.size)
  const parts = [`${t.direction === "send" ? "To" : "From"} ${peer}`, size]
  if (t.snr_db !== null) parts.push(`${Math.round(t.snr_db)} dB`)
  if (t.retries) parts.push(`${t.retries} ${t.retries === 1 ? "repeat" : "repeats"}`)
  if (t.signature) parts.push(t.signature)
  return parts.join(" · ")
}

export const canSave = (t: Transfer) => t.held && !isActive(t) && t.state !== "stopped"
