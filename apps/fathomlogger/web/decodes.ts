// What decoder programs read: the stations heard this session, what each
// program is doing, and what a decode says about a station's row.

import type { Decode, Decoder, SpotRow } from "./bus.ts"

const upper = (text: string) => text.trim().toUpperCase()
const bare = (call: string) => upper(call).split("/")
/** The same station, with or without `/P` and the like. */
const isMe = (to: string, own: string[]) => own.some((o) => o.trim() !== "" && bare(to).includes(upper(o)))

/** Seconds in one period of a mode, when the program does not say. */
const PERIODS: Record<string, number> = { FT8: 15, FT4: 7.5, FT2: 3.75, WSPR: 120, JT65: 60, JT9: 60, JT4: 60 }

/** Whether a decode came in the first or second of the two turns. Null when the mode has no known period. */
export function turnOf(d: Pick<Decode, "utcMs" | "mode">, periodS = 0): "even" | "odd" | null {
  const seconds = periodS || PERIODS[d.mode]
  return seconds ? (Math.floor((d.utcMs + 500) / (seconds * 1000)) % 2 === 0 ? "even" : "odd") : null
}

/** The report in a message, such as `-12` in `N0CALL K1ABC R-12`. */
export const reportIn = (message: string): string | null => /\sR?([+-]\d\d)$/.exec(message.trim())?.[1] ?? null

/** What an exchange with a station is, for its row. The first is the strongest. */
export type Exchange = "working" | "calling you" | null
export function exchangeOf(s: Pick<SpotRow, "call" | "decode">, decoders: Decoder[], own: string): Exchange {
  if (decoders.some((d) => d.dxCall !== "" && d.dxCall === s.call)) return "working"
  return s.decode?.to && isMe(s.decode.to, [own, ...decoders.map((d) => d.myCall)]) ? "calling you" : null
}

/** The last report each station gave the operator, and when. */
export function reportsTo(own: string[], decodes: Decode[]): Record<string, { db: string; atMs: number }> {
  const out: Record<string, { db: string; atMs: number }> = Object.create(null)
  for (const d of decodes) {
    const db = d.call && d.to && isMe(d.to, own) ? reportIn(d.message) : null
    if (db) out[d.call] = { db, atMs: d.utcMs }
  }
  return out
}

/** `12 s`, `4 min`. */
export function ageText(atMs: number, now: number): string {
  const s = Math.max(0, Math.floor((now - atMs) / 1000))
  return s < 60 ? `${s} s` : s < 3600 ? `${Math.floor(s / 60)} min` : `${Math.floor(s / 3600)} h ${Math.floor((s % 3600) / 60)} min`
}

export const dtText = (ms: number) => `${ms > 0 ? "+" : ms < 0 ? "−" : ""}${(Math.abs(ms) / 1000).toFixed(1)}`

/** What a decoder program does now, in words. */
export function doing(d: Decoder): string {
  if (d.transmitting) return `Transmitting${d.txMessage ? `: ${d.txMessage}` : ""}`
  if (d.dxCall) return `Set to call ${d.dxCall}${d.txEnabled ? ", sends in its turn" : ""}`
  return "Receiving"
}

/** One station heard since the window opened, or since the list was cleared. */
export type Heard = {
  call: string
  grids: string[]
  bands: string[]
  modes: string[]
  count: number
  firstMs: number
  lastMs: number
  bestDb: number
  /** The newest first. */
  last: Decode[]
}
export type Session = Map<string, Heard>
/** Messages kept for each station, and stations kept. */
const LAST = 20
const STATIONS = 5_000

const add = (list: string[], item: string | null | undefined) => (item && !list.includes(item) ? [...list, item] : list)

/** `session` with these decodes, in the order they came. One already in it changes nothing. */
export function hear(session: Session, decodes: Decode[]): Session {
  const next = new Map(session)
  for (const d of decodes) {
    if (!d.call || d.playback) continue
    const was = next.get(d.call)
    if (was?.last.some((l) => l.id === d.id)) continue
    // The newest station goes last, so the oldest is the first to go.
    next.delete(d.call)
    next.set(d.call, {
      call: d.call, grids: add(was?.grids ?? [], d.grid), bands: add(was?.bands ?? [], d.band), modes: add(was?.modes ?? [], d.mode),
      count: (was?.count ?? 0) + 1, firstMs: was?.firstMs ?? d.utcMs, lastMs: d.utcMs, bestDb: Math.max(was?.bestDb ?? -99, d.snr),
      last: [d, ...(was?.last ?? [])].slice(0, LAST),
    })
  }
  for (const call of next.keys()) {
    if (next.size <= STATIONS) break
    next.delete(call)
  }
  return next
}

/** `42 stations, 9 entities, 31 grids, 5 zones on 20M 40M`. */
export function sessionTotals(heard: Heard[], place: (call: string) => { entity: string | null; zone: number | null } | undefined): string {
  const some = (n: number, one: string, many: string) => (n ? `${n} ${n === 1 ? one : many}` : "")
  const placed = heard.map((h) => place(h.call))
  const size = (items: unknown[]) => new Set(items.filter(Boolean)).size
  const bands = [...new Set(heard.flatMap((h) => h.bands))]
  return [
    some(heard.length, "station", "stations") || "No stations",
    some(size(placed.map((p) => p?.entity)), "entity", "entities"),
    some(size(heard.flatMap((h) => h.grids.map((g) => g.slice(0, 4)))), "grid", "grids"),
    some(size(placed.map((p) => p?.zone)), "CQ zone", "CQ zones"),
  ].filter(Boolean).join(", ") + (bands.length ? ` on ${bands.join(" ")}` : "")
}
