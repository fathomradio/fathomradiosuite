import { clipsOf, type Clip } from "./voice.ts"
import type { ActivityRow } from "./api.ts"

/** What came of asking for reception reports, in words. */
export function fetchedText(call: string, side: "by" | "of", got: { reports: number; oldestMs: number }): string {
  if (got.reports === 0) return side === "by" ? `PSK Reporter gave no reports from ${call}.` : `PSK Reporter gave no reports of ${call}.`
  const n = `${got.reports} ${got.reports === 1 ? "report" : "reports"}`
  return `Took in ${n} ${side === "by" ? `from ${call}` : `of ${call}`}, the oldest from ${new Date(got.oldestMs).toISOString().slice(0, 16).replace("T", " ").replace(/:(?=\d\d$)/, "")} UTC. The log is unchanged.`
}

/** What a row is, in a word. */
export const kindOf = (r: { contact: number | null; happened: string | null }) =>
  r.contact !== null ? "Contact" : r.happened ? r.happened[0]!.toUpperCase() + r.happened.slice(1).replaceAll("_", " ") : "Heard"

/** The kinds of row that can be looked at by themselves. Empty is all of them. */
export const KINDS: readonly { id: string; name: string }[] = [
  { id: "", name: "Everything" },
  { id: "contact", name: "Contacts" },
  { id: "heard", name: "Heard stations" },
  { id: "message", name: "Messages" },
  { id: "frequency", name: "Frequencies" },
  { id: "equipment", name: "Equipment" },
  { id: "transfer", name: "Files" },
  { id: "recording", name: "Recordings" },
]

/** Whether a row is of the kind asked for. */
export const isKind = (r: { contact: number | null; happened: string | null }, kind: string) =>
  !kind || (r.contact !== null ? kind === "contact" : (r.happened ?? "heard") === kind)

/** When a station was there, as `2026-12-17 1944–1952`. The day is repeated only when it changed. */
export function stayText(since: string | null, at: string): string {
  if (!since) return at
  return `${since}–${since.slice(0, 10) === at.slice(0, 10) ? at.slice(11) : at}`
}

/** The call PSK Reporter is asked about by itself, or empty. Off unless switched on. */
export const RECEPTION_KEY = "fathomlogger.reception.call"
export const RECEPTION_EVERY_MS = 30 * 60_000

/** A row of the list, with the recordings that belong to it. */
export type TimelineRow = ActivityRow & { clips: Clip[] }

const clockOf = (ms: number) => new Date(ms).toISOString().slice(0, 16).replace("T", " ").replace(/:(?=\d\d$)/, "")

/**
 * The rows with their recordings. One that belongs to no contact is a row of
 * its own, unless the search asks for more than a call or a date.
 */
export function withClips(rows: readonly ActivityRow[], clips: readonly Clip[], query: string): TimelineRow[] {
  const out = rows.map((r): TimelineRow => ({ ...r, clips: r.contact === null ? [] : clipsOf(clips, { id: r.contact, date: r.at.slice(0, 10) }) }))
  const words = query.trim().split(/\s+/).filter(Boolean)
  const fits = (c: Clip) => words.every((w) => {
    const [, key, value] = /^(call|date):(.+)$/i.exec(w) ?? []
    return key?.toLowerCase() === "call" ? c.call === value.toUpperCase() : key ? clockOf(c.atMs).slice(0, 10) === value : false
  })
  const loose = clips.filter((c) => c.contact === null && fits(c)).map((c): TimelineRow => ({
    contact: null, happened: "recording", at: clockOf(c.atMs), since: null, call: c.call, mhz: c.freqHz ? String(c.freqHz / 1e6) : "", band: "", mode: c.mode, heardBy: "", comment: c.text, clips: [c],
  }))
  return loose.length ? [...out, ...loose].sort((a, b) => (a.at < b.at ? 1 : a.at > b.at ? -1 : 0)) : out
}
