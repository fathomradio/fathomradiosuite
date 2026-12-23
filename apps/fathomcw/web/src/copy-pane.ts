import type { Channel } from "./types"
import { baseCall, looksLikeCall } from "./stations.ts"

export const COPY_CAP = 4000

export type CopyEntry = {
  id: number
  text: string
  locked: boolean
  frequencyHz: number
  /** Where it is on the air. NaN while the dial is unknown. */
  rfHz: number
  wpm: number
  snrDb: number
  /** Kept when the signal goes, and taken up again when it comes back. */
  pinned: boolean
  /** Pinned, and nothing is decoded there now. */
  gone: boolean
  /** What the row held before the signal last went. */
  before: string
}

/** A row the operator deleted. It stays away until that signal ends and another starts. */
export type DeletedRow = { id: number; rfHz: number }

/** A signal that returns this close to a pinned row is the same one. */
const SAME_ROW_HZ = 40

const near = (a: number, b: number) => Object.is(a, b) || Math.abs(a - b) <= SAME_ROW_HZ

export function capText(text: string) {
  return text.length <= COPY_CAP ? text : text.slice(text.length - COPY_CAP)
}

/**
 * Follow new copy unless the pane is paused or that channel is locked. A
 * pinned row stays when its signal goes, and the next signal at that
 * frequency on the air carries on in it. So a retune does not lose it.
 */
export function followChannels(
  previous: CopyEntry[],
  channels: Channel[],
  paused: boolean,
  rfOf: (offsetHz: number) => number = (hz) => hz,
  deleted: DeletedRow[] = [],
): CopyEntry[] {
  if (paused) return previous
  const taken = new Set<CopyEntry>()
  const heard = channels.map((channel) => ({ channel, rfHz: rfOf(channel.frequencyHz) }))
  const shown = heard.filter(({ channel, rfHz }) => !deleted.some((row) => row.id === channel.id && near(row.rfHz, rfHz)))
  // A decoder keeps its id while it runs, also while the dial reading catches
  // up with a retune. A new recording starts the ids over with other text.
  const priors = shown.map(({ channel, rfHz }) => {
    const prior = previous.find((entry) => entry.id === channel.id &&
      !(entry.pinned && (entry.gone || !(near(entry.rfHz, rfHz) || (entry.text && channel.text.startsWith(entry.text.slice(0, 12)))))))
    if (prior) taken.add(prior)
    return prior
  })
  const rows = shown.map(({ channel, rfHz }, n) => {
    const now = { frequencyHz: channel.frequencyHz, rfHz, wpm: channel.wpm, snrDb: channel.snrDb }
    let prior = priors[n]
    if (!prior) {
      prior = previous.filter((entry) => entry.pinned && !taken.has(entry) && near(entry.rfHz, rfHz))
        .sort((a, b) => Math.abs(a.rfHz - rfHz) - Math.abs(b.rfHz - rfHz))[0]
      if (prior) {
        taken.add(prior)
        prior = { ...prior, before: prior.locked ? prior.before : capText([prior.before, prior.text].filter(Boolean).join(" ")) }
      }
    }
    if (prior?.locked) return { ...prior, ...now, id: channel.id, gone: false }
    return {
      id: channel.id,
      text: capText(channel.text),
      locked: false,
      ...now,
      pinned: prior?.pinned ?? false,
      gone: false,
      before: prior?.before ?? "",
    }
  })
  const kept = previous.filter((entry) => entry.pinned && !taken.has(entry)).map((entry) => ({ ...entry, gone: true }))
  // Pinned rows first, where they do not move as others come and go.
  const all = [...rows, ...kept]
  const pinned = all.filter((row) => row.pinned).sort((a, b) => a.rfHz - b.rfHz)
  return [...pinned, ...all.filter((row) => !row.pinned)]
}

/** Deleted rows whose signal is still there. The others may come back as new rows. */
export function stillDeleted(deleted: DeletedRow[], channels: Channel[], rfOf: (offsetHz: number) => number): DeletedRow[] {
  const left = deleted.filter((row) => channels.some((c) => c.id === row.id && near(rfOf(c.frequencyHz), row.rfHz)))
  return left.length === deleted.length ? deleted : left
}

/** One row by what it is, since a pinned row that lost its signal may share its id with a new one. */
const same = (a: CopyEntry, b: CopyEntry) => a.id === b.id && a.gone === b.gone && Object.is(a.rfHz, b.rfHz)

export function togglePin(rows: CopyEntry[], row: CopyEntry): CopyEntry[] {
  // Unpinning a row without a signal lets it go.
  return rows.flatMap((entry) => (!same(entry, row) ? [entry] : entry.pinned && entry.gone ? [] : [{ ...entry, pinned: !entry.pinned }]))
}

export function deleteRow(rows: CopyEntry[], row: CopyEntry): CopyEntry[] {
  return rows.filter((entry) => !same(entry, row))
}

/** The row's whole text, with what it held before the signal went. */
export function rowText(row: CopyEntry): string {
  return [row.before, row.text].filter(Boolean).join(" ").trim()
}

export function clearCopy(previous: CopyEntry[]): CopyEntry[] {
  return previous.map((entry) => ({ ...entry, text: "", before: "" }))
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
 * is a real portable one (`W1AMXY/P`, `DL/W1AMXY`): `W1AMXY/S` or `W1AMXY/4K` is a
 * misread, and so is `W1AMXY/5` once `W1AMXY/4` is the confirmed station.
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

/** A confirmed call sent as a portable call (`W1AMXY/P`, `DL/W1AMXY`,
 * `VP2E/W1AMXY`). Not when a confirmed station already uses that call from
 * another call area: then `W1AMXY/5` beside a confirmed `W1AMXY/4` is its
 * misread, a dit apart. A portable sign (`W1AMXY/P` beside `W1AMXY/4`) keys
 * nothing like a digit, so it stays plain. */
function portableOfTrusted(word: string, trusted: Set<string>): boolean {
  if (!word.includes("/")) return false
  const parts = word.split("/")
  // The home call is the confirmed part: `VP2E/W1AMXY` has two call shapes.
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
