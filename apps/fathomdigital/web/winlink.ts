// Words and checks for Winlink messages.

import type { WinlinkEntry, WinlinkView, WinlinkWay } from "./api.ts"
import type { Settings } from "./settings.ts"

/** A message that is being written. */
export type Written = { to: string; cc: string; subject: string; body: string; files: string[] }
export const NOTHING: Written = { to: "", cc: "", subject: "", body: "", files: [] }
export const isWritten = (w: Written) => Boolean(w.to || w.cc || w.subject || w.body || w.files.length)

export const unreadOf = (view: WinlinkView) => view.messages.filter((m) => m.unread).length

/** Calls and mail addresses, with commas, semicolons or spaces between them. */
export const listOf = (text: string) => text.split(/[\s,;]+/).filter(Boolean)

/** `SMTP:someone@example.org` is how a mail address stands in a message. */
export const nameOf = (address: string) => address.replace(/^SMTP:/i, "")

export function sizeText(bytes: number): string {
  return bytes < 1024 ? `${bytes} bytes` : `${(bytes / 1024).toFixed(1)} KB`
}

export function stateText(m: WinlinkEntry): string {
  switch (m.state) {
    case "waiting": return `Waits for the next connection${m.packed ? `, ${sizeText(m.packed)} to send` : ""}`
    case "delivered": return m.station ? `Delivered to ${m.station}` : "Delivered to a gateway. Whether it was read is unknown"
    case "refused": return "The other station refused it"
    case "received": return m.unread ? "New" : "Read"
  }
}

const NUMBER = /^[+-]?\d{1,3}([.,]\d+)?$/

/** Degrees as typed, north and east positive, or null. */
export function degrees(text: string, most: number): number | null {
  const t = text.trim()
  const value = Number(t.replace(",", "."))
  return NUMBER.test(t) && Math.abs(value) <= most ? value : null
}

/** The calls to fetch for besides one's own, each once. */
export const alsoOf = (s: Settings) => [...new Set(listOf(s.winlinkAlso.toUpperCase()))].filter((call) => call !== s.winlinkCall.trim().toUpperCase())

const plain = (addr: string) => addr.replace("localhost", "127.0.0.1")

/** The way to a gateway as it is set. */
export function wayOf(s: Settings): WinlinkWay {
  const to = s.winlinkTo.trim().toUpperCase()
  if (s.winlinkWay === "packet") return { way: "packet", tnc: plain(s.winlinkTnc), port: s.winlinkPort, to, via: listOf(s.winlinkVia.toUpperCase()) }
  return s.winlinkWay === "modem" ? { way: "modem", addr: plain(s.modem), to } : { way: "internet" }
}

/** Why there can be no connection now, or null. */
export function whyNotConnect(s: Settings, view: WinlinkView): string | null {
  if (!s.winlinkCall.trim()) return "Enter your callsign first"
  if (s.winlinkWay === "internet") return view.internet ? null : "Turn on Winlink over the internet first"
  return s.winlinkTo.trim() ? null : s.winlinkPeer ? "Enter the station first" : "Enter the gateway first"
}

/** Why no call can be waited for now, or null. */
export function whyNotWait(s: Settings): string | null {
  if (!s.winlinkCall.trim()) return "Enter your callsign first"
  // The modem gives what it receives to every program, and only one may answer.
  return s.winlinkWay === "modem" && s.files ? "Turn off receiving files under Files first" : null
}

/** How many waiting messages a station gets that is no gateway: those for itself alone. */
export function forStation(view: WinlinkView, to: string): number {
  const base = (call: string) => call.trim().toUpperCase().split("-")[0]
  return view.messages.filter((m) => m.state === "waiting" && [...m.to, ...m.cc].every((one) => base(one) === base(to))).length
}

/** What an answer to `m` begins with. */
export function answerTo(m: WinlinkEntry, body: string): { to: string; subject: string; body: string } {
  const subject = /^re:/i.test(m.subject) ? m.subject : `Re: ${m.subject}`
  const quoted = body.trimEnd().split("\n").map((line) => `> ${line}`)
  return { to: nameOf(m.from), subject, body: `\n\n${nameOf(m.from)} wrote:\n${quoted.join("\n")}\n` }
}
