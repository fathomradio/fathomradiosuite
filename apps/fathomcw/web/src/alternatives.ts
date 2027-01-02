// Other calls that an unsure one could be. Two calls are close when their
// keying is: a dit taken for a dah, one element lost, or a pause between
// letters taken for one inside a letter. Nothing here is a spot.
import { baseCall, looksLikeCall } from "./stations.ts"

const MORSE: Record<string, string> = {
  A: ".-", B: "-...", C: "-.-.", D: "-..", E: ".", F: "..-.", G: "--.", H: "....", I: "..", J: ".---", K: "-.-", L: ".-..", M: "--",
  N: "-.", O: "---", P: ".--.", Q: "--.-", R: ".-.", S: "...", T: "-", U: "..-", V: "...-", W: ".--", X: "-..-", Y: "-.--", Z: "--..",
  0: "-----", 1: ".----", 2: "..---", 3: "...--", 4: "....-", 5: ".....", 6: "-....", 7: "--...", 8: "---..", 9: "----.", "/": "-..-.",
}
/** Farther apart than this is another station. */
const MOST_ERRORS = 2

/** Dits, dahs, and a space between letters. */
export const keyed = (call: string) => [...call.toUpperCase()].map((letter) => MORSE[letter] ?? "").join(" ")

/** How many elements or pauses would have to be wrong, up to `most`, and `most + 1` beyond. */
export function errorsBetween(a: string, b: string, most = MOST_ERRORS): number {
  if (Math.abs(a.length - b.length) > most) return most + 1
  let row = Array.from({ length: b.length + 1 }, (_, n) => n)
  for (let i = 1; i <= a.length; i += 1) {
    const next = [i]
    let best = i
    for (let j = 1; j <= b.length; j += 1) {
      const cost = Math.min(row[j]! + 1, next[j - 1]! + 1, row[j - 1]! + (a[i - 1] === b[j - 1] ? 0 : 1))
      next.push(cost)
      best = Math.min(best, cost)
    }
    if (best > most) return most + 1
    row = next
  }
  return row[b.length]!
}

/** The calls of a Master.scp, each with its keying. */
export type Known = { call: string; keys: string }[]
export function knownCalls(master: string): Known {
  const calls = new Set<string>()
  for (const line of master.split(/\r?\n/)) {
    const call = line.trim().toUpperCase()
    if (call && !call.startsWith("#") && !call.startsWith("!") && looksLikeCall(call)) calls.add(call)
  }
  return [...calls].map((call) => ({ call, keys: keyed(call) }))
}

/** The calls of a list near a word do not change, and a long list takes a while. */
const nearby = new WeakMap<Known, Map<string, Known>>()
const KEPT = 200
function near(word: string, keys: string, known: Known): Known {
  const kept = nearby.get(known) ?? new Map<string, Known>()
  nearby.set(known, kept)
  let found = kept.get(word)
  if (!found) {
    found = known.filter((k) => errorsBetween(keys, k.keys) <= MOST_ERRORS)
    if (kept.size >= KEPT) kept.clear()
    kept.set(word, found)
  }
  return found
}

export type Alternative = { call: string; errors: number; /** Times it was read in the same copy. */ read: number; confirmed: boolean; listed: boolean }

/** What `word` could be instead, the likeliest first. */
export function alternatives(word: string, copy: string, confirmed: Iterable<string>, known: Known, most = 4): Alternative[] {
  const own = word.toUpperCase()
  const keys = keyed(own)
  const words = copy.toUpperCase().split(/\s+/)
  const spotted = new Set([...confirmed].map((call) => call.toUpperCase()))
  const found = new Map<string, Alternative>()
  const consider = (call: string, how: Partial<Alternative>, its = keyed(call)) => {
    const now = found.get(call)
    if (now) return void Object.assign(now, how)
    if (call === own) return
    const errors = errorsBetween(keys, its)
    if (errors <= MOST_ERRORS) found.set(call, { call, errors, read: words.filter((w) => w === call).length, confirmed: spotted.has(call), listed: false, ...how })
  }
  for (const other of new Set(words)) if (looksLikeCall(other)) consider(other, {})
  for (const call of spotted) consider(call, {})
  for (const { call, keys: its } of near(own, keys, known)) consider(call, { listed: true }, its)
  // Read more than once here says most. A list says that such a call exists.
  const weight = (a: Alternative) => (a.confirmed ? 4 : 0) + Math.min(a.read, 3) * 2 + (a.listed ? 1.5 : 0) - a.errors * 2
  return [...found.values()].sort((a, b) => weight(b) - weight(a) || a.call.localeCompare(b.call)).slice(0, most)
}

const plural = (n: number, of: string) => `${n} ${of}${n === 1 ? "" : "s"}`

/** Why it is offered. */
export const alternativeText = (a: Alternative) => [
  `${plural(a.errors, "element")} apart`, a.confirmed && "confirmed spot", a.read > 0 && `read ${plural(a.read, "time")} here`, a.listed && "in Master.scp",
].filter(Boolean).join(", ")

/** How far a call can be trusted, in words. */
export function trustText(call: string, copy: string, confirmed: boolean, known: Known | null): string {
  const read = copy.toUpperCase().split(/\s+/).filter((word) => word === call.toUpperCase()).length
  const listed = known?.length ? known.some((k) => k.call === call.toUpperCase() || k.call === baseCall(call)) : null
  return [confirmed ? "confirmed" : "not confirmed", `read ${plural(read, "time")}`, listed === null ? "" : listed ? "in Master.scp" : "not in Master.scp"].filter(Boolean).join(", ")
}
