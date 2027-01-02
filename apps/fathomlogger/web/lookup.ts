// Words for the callsign lookup: who a station is, and who said so.

import type { FoundStation, LookupSettings, LookupSource } from "./api.ts"

export const SOURCES: Record<Exclude<LookupSource, "lists" | "log">, { name: string; about: string; user?: string; secret?: string }> = {
  qrz: { name: "QRZ", about: "Worldwide. Your QRZ user name and password, not the logbook key. Without an XML subscription it gives only a few details.", user: "User name", secret: "Password" },
  hamqth: { name: "HamQTH", about: "Worldwide and free. Create an API key at HamQTH.com, in your settings under Apps and API keys. Its answers are only as good as the profiles there, so register and keep yours up to date.", secret: "API key" },
  callook: { name: "Callook", about: "US calls, from the FCC. Free, with no account." },
}

const nameOf = (s: LookupSource) => (s === "log" ? "your log" : s === "lists" ? "the call lists" : SOURCES[s].name)

/** Whether what was typed could be a whole call, and so is worth asking about. */
export const looksWhole = (call: string) => /^[A-Z0-9/]{3,20}$/.test(call.trim().toUpperCase()) && /[A-Z]/i.test(call) && /\d[A-Z]+(\/|$)/i.test(call.trim())

/** `Avery Example · Springfield, Hampden, MA · FN32aa, from the address`. */
export function stationParts(found: FoundStation): string[] {
  const s = found.station
  const place = [s.qth, s.county || s.counties?.join(" or "), s.state].filter(Boolean).join(", ")
  const grid = s.grid && `${s.grid}${s.about ? ", from the address" : ""}`
  const home = [place, s.country, grid].filter(Boolean).join(" · ")
  const cards = [s.lotw && "LoTW", s.eqsl && "eQSL", s.card && "cards"].filter(Boolean).join(", ")
  return [
    s.name,
    home && (found.home ? `at home: ${home}` : home),
    s.iota && `IOTA ${s.iota}`,
    s.class && `class ${s.class}`,
    s.qslVia && `QSL ${s.qslVia}`,
    cards && `takes ${cards}`,
  ].filter((p): p is string => Boolean(p))
}

/** `08:05`, the clock at the station without summer time. */
export function standardTime(offset: number, now: Date): string {
  return new Date(now.getTime() + offset * 60_000).toISOString().slice(11, 16)
}

/** Each call once, so one that was worked often is asked about once. */
export const callsToAsk = (rows: readonly { call: string }[]): string[] => [...new Set(rows.map((r) => r.call.toUpperCase()))].filter(looksWhole)

/** `From QRZ. Grid from Callook.` The source of most parts comes first. */
export function whoSaid(found: FoundStation): string {
  const by = new Map<LookupSource, string[]>()
  for (const [part, source] of Object.entries(found.from)) by.set(source, [...(by.get(source) ?? []), part])
  const [main, ...rest] = [...by].sort((a, b) => b[1].length - a[1].length)
  if (!main) return ""
  const words: Record<string, string> = { qth: "town", qslVia: "QSL route", iota: "IOTA" }
  return [`From ${nameOf(main[0])}.`, ...rest.map(([s, parts]) => {
    const list = parts.map((p) => words[p] ?? p).join(", ")
    return `${list[0].toUpperCase()}${list.slice(1)} from ${nameOf(s)}.`
  })].join(" ")
}

/** Whether a lookup service or call list said any of it. The log's part has its own place. */
export const fromService = (found: FoundStation | null): found is FoundStation =>
  found !== null && Object.values(found.from).some((s) => s !== "log")

/** `source` one place earlier. */
export function earlier(order: LookupSettings["order"], source: LookupSource): LookupSettings["order"] {
  const at = order.indexOf(source as LookupSettings["order"][number])
  if (at < 1) return order
  const next = [...order]
  ;[next[at - 1], next[at]] = [next[at], next[at - 1]]
  return next
}
