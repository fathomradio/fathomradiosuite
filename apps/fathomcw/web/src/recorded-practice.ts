// Practice with a recording: its signals cut into parts to copy by ear, and
// scored against what the decoder read. The decoder can be wrong too, so the
// words that it could not read are left out of the score.
import { wordsOf, type Word } from "./conversation.ts"
import type { Channel } from "./types.ts"

/** Fewer characters than this are not worth a lesson. */
const LEAST = 10
/** A character ends at its time. This is room for its sound before that. */
const LEAD_S = 1.5
const TAIL_S = 0.5

export type Part = { fromS: number; toS: number; words: string[] }

const letters = (words: readonly string[]) => words.filter(readable).join("").length
/** A `*` is a pattern that is no character. */
const readable = (word: string) => word !== "" && !word.includes("*")

/** The signals with enough copy to practise with, and the parts of each. */
export function lessonSignals(channels: readonly Channel[], partSeconds: number): { channel: Channel; parts: Part[] }[] {
  return channels
    .map((channel) => {
      const chars = (channel.chars ?? []).map(({ ch, timeSec }) => ({ ch, atMs: timeSec * 1000 }))
      return { channel, parts: partsOf(wordsOf({ chars }), partSeconds) }
    })
    .filter(({ parts }) => parts.length > 0)
}

/** Whole words, about `seconds` at a time. */
function partsOf(words: readonly Word[], seconds: number): Part[] {
  const parts: Part[] = []
  let start = 0
  words.forEach((word, n) => {
    const next = words[n + 1]
    if (next && next.endMs - words[start]!.atMs <= seconds * 1000) return
    const own = words.slice(start, n + 1).map((w) => w.text)
    const before = words[start - 1]?.endMs ?? -Infinity
    const from = Math.max(0, words[start]!.atMs / 1000 - LEAD_S, before / 1000 + 0.05)
    if (letters(own) >= LEAST) parts.push({ fromS: from, toS: word.endMs / 1000 + TAIL_S, words: own })
    start = n + 1
  })
  return parts
}

/** Letters of a copy as they are scored: no spaces, no case, and a prosign as its letters. */
const plain = (text: string) => text.toUpperCase().replace(/[\s<>]/g, "")

/**
 * What to score: the readable words, and the learner's copy without what was
 * written where a word could not be read. Such a word takes up to two letters
 * more than it has.
 */
export function toScore(words: readonly string[], written: string): { sent: string; written: string } {
  type Item = { ch: string; room: number }
  const items = words.flatMap((word): Item[] => (readable(word) ? [...plain(word)].map((ch) => ({ ch, room: 0 })) : [{ ch: "", room: word.length + 2 }]))
  const copy = [...plain(written)]
  const sent = items.map((item) => item.ch).join("")
  if (items.every((item) => item.room === 0)) return { sent, written: copy.join("") }
  const width = copy.length + 1
  const cost = new Uint16Array((items.length + 1) * width)
  /** Letters of the copy that item `i` takes when `j` are used up to it. */
  const step = (i: number, j: number): [number, number] => {
    const item = items[i - 1]!
    const above = (i - 1) * width
    let best = cost[above + j]! + (item.room ? 0 : 1)
    let taken = 0
    const most = item.room ? Math.min(item.room, j) : Math.min(1, j)
    for (let n = 1; n <= most; n += 1) {
      const c = cost[above + j - n]! + (item.room || copy[j - 1] === item.ch ? 0 : 1)
      // On a tie a wrong letter is a confusion, not a miss and an extra.
      if (c < best || (c === best && !item.room)) {
        best = c
        taken = n
      }
    }
    if (j > 0 && cost[i * width + j - 1]! + 1 < best) return [cost[i * width + j - 1]! + 1, -1]
    return [best, taken]
  }
  for (let j = 0; j < width; j += 1) cost[j] = j
  for (let i = 1; i <= items.length; i += 1) for (let j = 0; j < width; j += 1) cost[i * width + j] = step(i, j)[0]
  const kept: string[] = []
  let j = copy.length
  for (let i = items.length; i > 0; ) {
    const [, taken] = step(i, j)
    if (taken === -1) kept.push(copy[--j]!)
    else {
      if (items[i - 1]!.room === 0 && taken === 1) kept.push(copy[j - 1]!)
      j -= taken
      i -= 1
    }
  }
  while (j > 0) kept.push(copy[--j]!)
  return { sent, written: kept.reverse().join("") }
}
