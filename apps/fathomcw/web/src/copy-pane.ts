import type { Channel } from "./types"
import { baseCall, looksLikeCall } from "./stations.ts"

export const COPY_CAP = 4000

export type CopyEntry = {
  id: number
  text: string
  locked: boolean
  frequencyHz: number
  wpm: number
  snrDb: number
}

export function capText(text: string) {
  return text.length <= COPY_CAP ? text : text.slice(text.length - COPY_CAP)
}

/** Follow new copy unless the pane is paused or that channel is locked. */
export function followChannels(previous: CopyEntry[], channels: Channel[], paused: boolean): CopyEntry[] {
  if (paused) return previous
  return channels.map((channel) => {
    const prior = previous.find((entry) => entry.id === channel.id)
    if (prior?.locked) {
      return { ...prior, frequencyHz: channel.frequencyHz, wpm: channel.wpm, snrDb: channel.snrDb }
    }
    return {
      id: channel.id,
      text: capText(channel.text),
      locked: false,
      frequencyHz: channel.frequencyHz,
      wpm: channel.wpm,
      snrDb: channel.snrDb,
    }
  })
}

export function clearCopy(previous: CopyEntry[]): CopyEntry[] {
  return previous.map((entry) => ({ ...entry, text: "" }))
}

export function toggleLock(previous: CopyEntry[], id: number): CopyEntry[] {
  return previous.map((entry) => (entry.id === id ? { ...entry, locked: !entry.locked } : entry))
}

export type CopyPiece = { text: string; unsure: boolean }

/**
 * Call-shaped words in a row of copy that nothing backs up: not a confirmed
 * call and not sent twice the same way in the row.
 * They are most often busts (`W9AXYE` beside `W9AXYZ`) or a broken report
 * that happens to look like a call (`57ON`), so the copy shows them faint.
 *
 * Two more kinds are faint whether or not they look like a call, because a
 * confirmed call shows they are its misreads: a word that holds the call with
 * more run into it (`TESTK8AXLR`, `K1ABCK`), and a word a letter or two off it
 * (`KWMABC` for `K1ABC`). Sending either twice does not make it right.
 * A confirmed call with a slash only counts as that call when the slash part
 * is a real portable one (`W1AXXY/P`, `DL/W1AXXY`): `W1AXXY/S` or `W1AXXY/4K` is a
 * misread, and so is `W1AXXY/5` once `W1AXXY/4` is the confirmed station.
 */
export function unsureCalls(text: string, known: Iterable<string>): Set<string> {
  const trusted = new Set<string>()
  for (const call of known) {
    if (!call) continue
    trusted.add(call.toUpperCase())
    trusted.add(baseCall(call))
  }
  const words = text.toUpperCase().split(/\s+/).filter(Boolean)
  const count = new Map<string, number>()
  for (const word of words) count.set(word, (count.get(word) ?? 0) + 1)
  const out = new Set<string>()
  for (const word of words) {
    if (trusted.has(word) || portableOfTrusted(word, trusted)) continue
    if (misreadOfTrusted(word, trusted)) {
      out.add(word)
      continue
    }
    if (!looksLikeCall(word)) continue
    if ((count.get(word) ?? 0) >= 2) continue
    out.add(word)
  }
  return out
}

/** What may follow a call after a slash: a call area or a portable sign. */
const PORTABLE_SUFFIX = /^(?:[0-9]|P|M|MM|AM|QRP|A)$/
/** What may come before it: a country prefix such as `DL`, `F`, `VP2E`. */
const PORTABLE_PREFIX = /^(?=.*[A-Z])[A-Z0-9]{1,4}$/

/** A confirmed call sent as a portable call (`W1AXXY/P`, `DL/W1AXXY`,
 * `VP2E/W1AXXY`). Not when a confirmed station already uses that call from
 * another call area: then `W1AXXY/5` beside a confirmed `W1AXXY/4` is its
 * misread, a dit apart. A portable sign (`W1AXXY/P` beside `W1AXXY/4`) keys
 * nothing like a digit, so it stays plain. */
function portableOfTrusted(word: string, trusted: Set<string>): boolean {
  if (!word.includes("/")) return false
  const parts = word.split("/")
  // The home call is the confirmed part: `VP2E/W1AXXY` has two call shapes.
  const at = parts.findIndex((part) => trusted.has(part))
  if (at < 0) return false
  const base = parts[at]
  const ok = parts.every((part, n) =>
    n === at ? true : n < at ? PORTABLE_PREFIX.test(part) : PORTABLE_SUFFIX.test(part),
  )
  if (!ok) return false
  const area = (call: string) => /\/[0-9]$/.test(call)
  for (const call of trusted) {
    if (call === word || !call.includes("/") || !call.split("/").includes(base)) continue
    if (area(call) && area(word)) return false
  }
  return true
}

/** Words of a contest or ragchew exchange that a call can never be misread as. */
const EXCHANGE_WORDS = new Set([
  "CQ", "DE", "TEST", "QRZ", "TU", "TNX", "TKS", "UR", "RST", "NAME", "QTH", "HR", "ES",
  "FB", "OP", "AGN", "PSE", "BK", "KN", "SK", "AR", "73", "88", "5NN", "599", "GM", "GA",
  "GE", "DR", "OM", "YL", "WX", "RIG", "ANT", "PWR", "QSL", "QSO", "QRL", "QRS", "QRQ",
])

/** A confirmed call with more run into it, or the same length or so with one
 * or two letters wrong. Short calls only count when the word holds them whole:
 * a letter or two off a four-letter call is too easy to hit by chance. */
function misreadOfTrusted(word: string, trusted: Set<string>): boolean {
  if (word.length < 4 || EXCHANGE_WORDS.has(word) || !/^[A-Z0-9/]+$/.test(word)) return false
  for (const call of trusted) {
    if (call.length < 3 || call === word) continue
    if (word.length > call.length && word.includes(call)) return true
    if (call.length >= 5 && Math.abs(word.length - call.length) <= 1 && editDistance(word, call) <= 2) {
      return true
    }
  }
  return false
}

function editDistance(a: string, b: string): number {
  let prev = Array.from({ length: b.length + 1 }, (_, j) => j)
  for (let i = 1; i <= a.length; i++) {
    const row = [i]
    for (let j = 1; j <= b.length; j++) {
      row[j] = Math.min(prev[j] + 1, row[j - 1] + 1, prev[j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1))
    }
    prev = row
  }
  return prev[b.length]
}

/** The row split at its spaces, each word marked when it is an unsure call. */
export function copyPieces(text: string, known: Iterable<string>): CopyPiece[] {
  const unsure = unsureCalls(text, known)
  return text
    .split(/(\s+)/)
    .filter(Boolean)
    .map((piece) => ({ text: piece, unsure: unsure.has(piece.toUpperCase()) }))
}
