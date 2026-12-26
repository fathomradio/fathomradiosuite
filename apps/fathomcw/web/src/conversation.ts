// Two sides of a contact, put back together from what was copied. The two may
// send on one frequency, where one row of copy holds both, or apart, where
// each has a row of its own.
import { baseCall, looksLikeCall } from "./stations.ts"

export type Track = { id: string; call: string; rfHz: number; chars: { ch: string; atMs: number }[] }
/** One turn. `sure` is off when only the taking of turns says who it was. */
export type Over = { atMs: number; endMs: number; from: string; sure: boolean; rfHz: number; text: string }

/** A pause this long ends a turn, and a shorter one does after a sign that ends it. */
const PAUSE_MS = 4000
const AFTER_SIGN_MS = 1800
/** One station that goes on after such a pause is still in its turn. */
const SAME_TURN_MS = 10_000
/** Stations farther apart do not work each other. */
const FAR_HZ = 30_000
const ENDS = new Set(["K", "KN", "<KN>", "BK", "SK", "<SK>", "AR", "+"])

export type Word = { text: string; atMs: number; endMs: number }

/** The words of a track, by time. Two stations a few hertz apart can share a
 * row, each copied by a decoder of its own, one copy after the other. */
export function wordsOf(track: Pick<Track, "chars">): Word[] {
  const copies: Track["chars"][] = [[]]
  let before = -Infinity
  for (const timed of track.chars) {
    if (timed.atMs < before - 1000) copies.push([])
    copies.at(-1)!.push(timed)
    before = timed.atMs
  }
  const all = copies.map(split)
  if (all.length === 1) return all[0]!
  // While one of them sends, the other's decoder reads it at the wrong speed,
  // as a run of dits. The good copy of that time is the one to keep.
  const spans = all.map((words) => turnsOf(words).filter((turn) => !blurred(turn.map((word) => word.text).join(""))).map((turn) => [turn[0]!.atMs, turn.at(-1)!.endMs] as const))
  return all.flatMap((words, own) => words.filter((word) => !(blurred(word.text) && spans.some((turns, n) => n !== own && turns.some(([from, to]) => word.endMs >= from && word.atMs <= to)))))
    .sort((a, b) => a.atMs - b.atMs)
}

/** Mostly letters made of dits alone. */
const blurred = (text: string) => (text.match(/[EISH5*]/g)?.length ?? 0) >= 0.6 * text.length

function split(chars: Track["chars"]): Word[] {
  const words: Word[] = []
  let open = false
  for (const { ch, atMs } of chars) {
    if (/^\s*$/.test(ch)) open = false
    else if (open) {
      const last = words.at(-1)!
      last.text += ch.toUpperCase()
      last.endMs = atMs
    } else {
      words.push({ text: ch.toUpperCase(), atMs, endMs: atMs })
      open = true
    }
  }
  return words
}

function turnsOf(words: Word[]): Word[][] {
  const turns: Word[][] = []
  for (const word of words) {
    const last = turns.at(-1)?.at(-1)
    const pause = last ? word.atMs - last.endMs : Infinity
    if (last && pause <= (ENDS.has(last.text) ? AFTER_SIGN_MS : PAUSE_MS)) turns.at(-1)!.push(word)
    else turns.push([word])
  }
  return turns
}

/** The call after each DE. */
const signed = (words: Word[]) => words.flatMap((word, n) => (word.text === "DE" && looksLikeCall(words[n + 1]?.text ?? "") ? [words[n + 1]!.text] : []))
const same = (a: string, b: string) => a !== "" && b !== "" && baseCall(a) === baseCall(b)
const REPORT = /^(?:5NN|[1-5][1-9N][9N])$/

function oversOf(track: Track, words: Word[]): Over[] {
  const names = signed(words)
  // Whoever signed most is first, so a misread call is not a second station.
  const count = (call: string) => names.filter((name) => same(name, call)).length
  const calls = [...new Set(names.map(baseCall))].map((base) => names.find((name) => baseCall(name) === base)!).sort((a, b) => count(b) - count(a))
  const two = calls.length > 1 ? calls.slice(0, 2) : null
  const other = (call: string) => (two ? (same(call, two[0]!) ? two[1]! : two[0]!) : "")
  let last = ""
  return turnsOf(words).map((turn) => {
    const signs = signed(turn)
    let from = track.call || calls[0] || ""
    let sure = from !== ""
    if (two) {
      const own = signs.at(-1)
      const first = turn[0]!.text
      if (own && two.some((call) => same(call, own))) from = own
      // `K1AMXT 5NN` comes from the other one.
      else if (two.some((call) => same(call, first)) && turn.slice(1, 4).some((word) => REPORT.test(word.text))) from = other(first)
      else {
        from = last ? other(last) : ""
        sure = false
      }
    }
    last = from
    return { atMs: turn[0]!.atMs, endMs: turn.at(-1)!.endMs, from, sure, rfHz: track.rfHz, text: turn.map((word) => word.text).join(" ") }
  })
}

/** The turns of the picked track and of the stations it works, by time. */
export function conversation(tracks: readonly Track[], picked: string): Over[] {
  const main = tracks.find((track) => track.id === picked)
  if (!main) return []
  const words = new Map(tracks.map((track) => [track.id, wordsOf(track)]))
  const names = (track: Track, call: string) => call !== "" && words.get(track.id)!.some((word) => looksLikeCall(word.text) && same(word.text, call))
  const joined = tracks.filter((track) => track === main || (Math.abs(track.rfHz - main.rfHz) <= FAR_HZ && !same(track.call, main.call) && (names(main, track.call) || names(track, main.call))))
  const overs = joined.flatMap((track) => oversOf(track, words.get(track.id)!)).sort((a, b) => a.atMs - b.atMs)
  const out: Over[] = []
  for (const over of overs) {
    const last = out.at(-1)
    if (last && last.rfHz === over.rfHz && last.from === over.from && over.sure && last.sure && over.atMs - last.endMs <= SAME_TURN_MS) {
      last.text += ` ${over.text}`
      last.endMs = over.endMs
    } else out.push({ ...over })
  }
  return out
}

/** Whether there are two sides to show. */
export const twoSides = (overs: readonly Over[]) => new Set(overs.map((over) => baseCall(over.from)).filter(Boolean)).size > 1
