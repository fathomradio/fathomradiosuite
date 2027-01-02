// Whether a station listens away from where it sends, and where. From its
// copy and from the other stations being copied. It tunes and sends nothing.
import { baseCall, looksLikeCall } from "./stations.ts"

/** Closer than this a caller is simply off frequency. */
const APART_HZ = 250
/** No pile spreads farther. */
const FAR_HZ = 30_000
/** Where callers are looked for when no number was sent. */
const USUAL_HZ = 5_000
/** Only what it sent lately counts. */
const LATELY = 240

const SIDE: Record<string, 1 | -1> = { UP: 1, DN: -1, DWN: -1, DOWN: -1 }
/** A station says "UP" after one of these, or after its own call. "WARM UP" is talk. */
const BEFORE = new Set(["TU", "QRZ", "QRZ?", "QSX", "DX", "K", "CQ", "TEST", "PSE"])
const REPORT = /^(?:5NN|[1-5][1-9N][9N])$/

export type Other = { call: string; rfHz: number }
export type Split = {
  /** What it sent, such as `UP 2`, or "" when only the answers show it. */
  said: string
  /** Where it listens, in Hz from where it sends. Null when nobody said. */
  range: [number, number] | null
  side: 1 | -1
  /** Whom it answered last and how far away, the newest first. */
  answered: { call: string; offsetHz: number }[]
  /** The offsets of the stations that send on that side, sorted. */
  callers: number[]
}

type Said = Pick<Split, "said" | "range" | "side">

function lastSaid(words: string[], own: string, rfHz: number): Said | null {
  let found: Said | null = null
  let since = 0
  for (let n = 0; n < words.length; n += 1) {
    const [, way, joined] = /^(UP|DN|DWN|DOWN|QSX)(\d.*)?$/.exec(words[n]) ?? []
    if (!way) {
      // Its calls since then without the word.
      if (own && baseCall(words[n]) === own) since += 1
      continue
    }
    const before = words[n - 1] ?? ""
    const again = found !== null && /^(UP|DN|DWN|DOWN)/.test(before)
    if (!again && !BEFORE.has(before) && !(own && baseCall(before) === own)) continue
    const number = joined ?? (/^\d+(\.\d+)?(-\d+)?$/.test(words[n + 1] ?? "") ? words[n + 1] : "")
    const [low, high = low] = number.split("-").map(Number)
    if (way === "QSX") {
      // A frequency: 14028, or 028 and 28 within the same megahertz.
      if (!number || !Number.isFinite(low)) continue
      const at = low >= 1000 ? low * 1000 : Math.floor(rfHz / 1e6) * 1e6 + low * 1000
      const offset = at - rfHz
      if (Math.abs(offset) < APART_HZ || Math.abs(offset) > FAR_HZ) continue
      found = { said: `QSX ${number}`, range: [offset, offset], side: offset > 0 ? 1 : -1 }
    } else {
      const side = SIDE[way]
      const ok = number !== "" && low > 0 && high >= low && high * 1000 <= FAR_HZ
      const edges = [low * 1000 * side, high * 1000 * side].sort((a, b) => a - b) as [number, number]
      // "UP UP" and "UP 2 UP" say no less than the one before.
      if (again && !ok && found!.side === side) continue
      found = { said: `${side > 0 ? "UP" : "DOWN"}${ok ? ` ${number}` : ""}`, range: ok ? edges : null, side }
    }
    since = 0
  }
  // It went on without it for a while, so it stopped working split.
  return since >= 4 ? null : found
}

/** Calls it gave a report to, the newest first. */
function reported(words: string[], own: string): string[] {
  const calls: string[] = []
  words.forEach((word, n) => {
    if (!looksLikeCall(word) || baseCall(word) === own) return
    // `K1AMXT 5NN`, and the call twice before it.
    const next = words[n + 1] === word ? words[n + 2] : words[n + 1]
    if (REPORT.test(next ?? "") && !calls.includes(word)) calls.unshift(word)
  })
  return calls
}

/** What is known of the split of the station that sent `text` at `rfHz`, or null. */
export function splitOf(station: { call: string; rfHz: number; text: string }, others: readonly Other[]): Split | null {
  const own = station.call ? baseCall(station.call) : ""
  const words = station.text.slice(-LATELY).toUpperCase().split(/[^A-Z0-9/?.-]+/).filter(Boolean)
  const said = lastSaid(words, own, station.rfHz)
  const away = others.map((o) => ({ call: o.call, offsetHz: Math.round(o.rfHz - station.rfHz) }))
    .filter((o) => Math.abs(o.offsetHz) >= APART_HZ && Math.abs(o.offsetHz) <= FAR_HZ)
  const answered = reported(words, own).flatMap((call) => {
    const at = away.find((o) => o.call !== "" && baseCall(o.call) === baseCall(call))
    return at ? [at] : []
  })
  // One station it answered may be running its own frequency nearby. Two on
  // the same side are no chance.
  const side = said?.side ?? (answered.length > 1 && answered.every((a) => a.offsetHz > 0 === answered[0]!.offsetHz > 0) ? (answered[0]!.offsetHz > 0 ? 1 : -1) : 0)
  if (side === 0) return null
  const there = answered.filter((a) => Math.sign(a.offsetHz) === side)
  const far = Math.max(USUAL_HZ, ...(said?.range ?? []).map((hz) => Math.abs(hz) + 1000), ...there.map((a) => Math.abs(a.offsetHz) + 1000))
  const callers = away.map((o) => o.offsetHz).filter((hz) => Math.sign(hz) === side && Math.abs(hz) <= far).sort((a, b) => a - b)
  return { said: said?.said ?? "", range: said?.range ?? null, side, answered: there.slice(0, 3), callers }
}

const kHz = (hz: number) => String(Math.round(Math.abs(hz) / 100) / 10)
const way = (hz: number) => (hz > 0 ? "up" : "down")

/** Where to call: near the last one it answered, else the middle of what it said. Null when nothing says. */
export function whereToCall(split: Split): number | null {
  if (split.answered[0]) return split.answered[0].offsetHz
  return split.range ? Math.round((split.range[0] + split.range[1]) / 2) : null
}

/** For a person, in whole sentences. */
export function splitText(split: Split): string {
  const parts = [split.said ? `Works split: it sent ${split.said}.` : "Seems to work split."]
  const last = split.answered[0]
  if (last) parts.push(`It last answered ${last.call}, ${kHz(last.offsetHz)} kHz ${way(last.offsetHz)}.`)
  const [near, far] = [split.callers[0], split.callers.at(-1)]
  if (near !== undefined && far !== undefined) {
    const [a, b] = split.side > 0 ? [near, far] : [far, near]
    const n = split.callers.length
    parts.push(n === 1 ? `One station is heard ${kHz(a)} kHz ${way(a)}.` : `${n} stations are heard from ${kHz(a)} to ${kHz(b)} kHz ${way(a)}.`)
  }
  return parts.join(" ")
}
