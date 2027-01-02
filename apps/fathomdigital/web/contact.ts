// What a finished contact is, for the logger. It is read from the messages in
// the list, never made up: what was not received stays empty.

import type { Row } from "./decodes.ts"
import type { Contact } from "./api.ts"
import { isJs8, PERIOD } from "./settings.ts"

/** One side's message to the other, without the two callsigns. */
type Said = { rest: string[]; row: Row }

const bare = (word: string) => word.replace(/^<|>$/g, "").toUpperCase()
const isGrid = (word: string) => /^[A-R]{2}\d{2}$/.test(word) && word !== "RR73"
const isReport = (word: string) => /^R?[+-]\d{2}$/.test(word)

/** What `from` said to `to`, oldest first. A message for someone else never counts. */
function said(rows: Row[], to: string, from: string): Said[] {
  return rows.flatMap((row) => {
    if (row.kind === "repeat" || row.kind === "note" || row.played) return []
    // JS8 names the sender first, perhaps with a grid when it is sent here.
    const js8 = isJs8(row.mode) ? /^([^\s:]+)[^:]*:\s*(\S+)\s*(.*)$/.exec(row.text.trim()) : null
    const words = (js8 ? `${js8[2]} ${js8[1]} ${js8[3]}` : row.text.trim()).split(/\s+/).map(bare)
    if (words[0] === "TU;") words.shift()
    return words[0] === to && words[1] === from ? [{ rest: words.slice(2), row }] : []
  })
}

/** The exchange of the newest message that has one, without a report or the R before it. */
function exchangeOf(list: Said[]): string {
  for (const { rest } of [...list].reverse()) {
    const words = rest[0] === "R" ? rest.slice(1) : rest
    if (words.length === 1 && isGrid(words[0]!)) return words[0]!
    if (words.length !== 2) continue
    // European VHF: the report is in front of the serial number.
    const numbered = /^5[2-9](\d{4})$/.exec(words[0]!)
    if (numbered) return `${String(Number(numbered[1])).padStart(3, "0")} ${words[1]!}`
    // A roundup's strength is a report. The logger has its own place for one.
    return /^5[2-9]9$/.test(words[0]!) ? words[1]! : words.join(" ")
  }
  return ""
}

const reportOf = (list: Said[]) => list.flatMap(({ rest }) => rest.filter(isReport)).at(-1)?.replace(/^R/, "") ?? ""

/** What one station was sent, so a repeat has the same number. */
export type Sent = { call: string; exchange: string }

/**
 * The exchange to send to `call`: what it was sent already, or else the
 * logger's, which counts up with each contact logged, or else your own. An
 * empty `logger` means that it is not followed.
 */
export function exchangeFor(call: string, sent: Sent | null, logger: string, own: string): string {
  if (!logger) return own.trim().toUpperCase()
  return call && sent?.call === call ? sent.exchange : logger.trim().toUpperCase()
}

export type Exchanged = { atMs: number | null; grid: string; sent: string; rcvd: string; note: string }

/** A contact with `call` in a mode with periods, from the messages of the last ten minutes, or 40 in modes that take a minute for each. */
export function exchanged(rows: Row[], own: string, call: string, contest: boolean, now: number): Exchanged {
  const [me, other] = [bare(own.trim()), bare(call.trim())]
  if (!me || !other) return { atMs: null, grid: "", sent: "", rcvd: "", note: "" }
  const recent = rows.filter((row) => now - row.atMs < Math.max(600_000, 40 * (PERIOD[row.mode]?.ms ?? 0)))
  const [theirs, mine] = [said(recent.filter((r) => r.kind !== "sent"), me, other), said(recent.filter((r) => r.kind === "sent"), other, me)]
  const grid = theirs.flatMap(({ rest }) => rest.filter(isGrid)).at(-1) ?? ""
  const [out, back] = [reportOf(mine), reportOf(theirs)]
  return {
    atMs: [...theirs, ...mine].reduce<number | null>((last, { row }) => Math.max(last ?? 0, row.atMs), null),
    grid,
    // Outside a contest a grid is a grid, and no exchange.
    sent: contest ? exchangeOf(mine) : "",
    rcvd: contest ? exchangeOf(theirs) : "",
    note: [out && `Report sent ${out}`, back && `received ${back}`].filter(Boolean).join(", "),
  }
}

/** A contact in FT8 or FT4 for the logger, or null while the dial or the mode is not known. */
export function contactWith(rows: Row[], own: string, call: string, mode: string, dialHz: number | null, contest: boolean, now: number): Contact | null {
  const adif = adifMode(mode)
  if (dialHz === null || !adif) return null
  const heard = exchanged(rows, own, call, contest, now)
  return { call, hz: dialHz, mode: adif, utcMs: heard.atMs ?? now, grid: heard.grid, note: heard.note, exchangeSent: heard.sent, exchangeRcvd: heard.rcvd }
}

const CALL = /^(?:[A-Z0-9]{1,4}\/)?(?:[A-Z]{1,2}|[A-Z]\d|\d[A-Z]{1,2})\d{1,4}[A-Z]{1,5}(?:\/[A-Z0-9]{1,4})*$/
const PLACE = /^[A-R]{2}\d{2}([A-X]{2})?$/

/** What a word of received text may be for a contact. Null for words that are neither. */
export function wordOf(word: string): { call: string } | { exchange: string } | null {
  const plain = word.toUpperCase().replace(/^[^A-Z0-9]+|[^A-Z0-9]+$/g, "")
  if (CALL.test(plain) && !PLACE.test(plain)) return { call: plain }
  // `599` is the report, and `599012` has the number behind it.
  const rest = plain.replace(/^5[1-9N][9N](?=.)/, "").replace(/^-/, "")
  if (!/^[A-Z0-9/-]{1,10}$/.test(rest) || /^5[1-9]9$/.test(plain) || ["DE", "CQ", "TEST", "TU", "QRZ", "K", "AGN", "BK"].includes(rest)) return null
  return { exchange: rest }
}

/** Words clicked shortly after each other are one exchange, such as `14 CT`. */
export const JOIN_MS = 4_000

/** The message names this station. */
export const names = (text: string, call: string) => call !== "" && text.toUpperCase().split(/[\s<>;]+/).includes(call)

const APPS: Record<string, string> = { fathomlogger: "FathomLogger", fathomcw: "FathomCW", fathomsatellite: "FathomSatellite", fathomsdr: "FathomSDR" }
export const appName = (id: string) => APPS[id] ?? id

/** ADIF's name for a mode that contacts are made in, or null for one the operator names in the logger. */
export function adifMode(id: string): string | null {
  if (id === "ft8" || id === "ft4") return id.toUpperCase()
  if (isJs8(id)) return "JS8"
  const jt = /^(jt65|jt9|jt4)-[a-h]$/.exec(id)
  if (jt) return jt[1]!.toUpperCase()
  if (id.startsWith("rtty")) return "RTTY"
  if (id.startsWith("olivia")) return "OLIVIA"
  if (id.startsWith("contestia")) return "CONTESTI"
  if (id.startsWith("mt63")) return "MT63"
  return /^(q?psk|mfsk)\d+$/.test(id) ? id.toUpperCase() : null
}

/** Why a mode must not be used in the contest that the logger is in, or null. */
export function barred(contest: string, mode: string): string | null {
  return contest === "WFD" && (mode === "ft8" || mode === "ft4") ? "Winter Field Day does not count FT8 and FT4 contacts" : null
}
