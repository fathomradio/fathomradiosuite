// Offline copy is decoded in overlapping slices. These keep each character's
// time (seconds from the start of the recording) through the stitching, so
// playback can show how far the copy has got.

import type { TimedChar } from "./types"

const BLANK = /^[ \t]$/

export function joinChars(chars: TimedChar[]): string {
  return chars.map((timed) => timed.ch).join("")
}

export function trimChars(chars: TimedChar[]): TimedChar[] {
  let start = 0
  let end = chars.length
  while (start < end && /^\s+$/.test(chars[start].ch)) start += 1
  while (end > start && /^\s+$/.test(chars[end - 1].ch)) end -= 1
  return chars.slice(start, end)
}

/** `a` then `b`, a space between them if neither has one, runs of blanks squeezed. */
export function appendChars(a: TimedChar[], b: TimedChar[]): TimedChar[] {
  const out = [...a]
  const last = out[out.length - 1]
  if (last && b.length && !/\s$/.test(last.ch) && !/^\s/.test(b[0].ch)) out.push({ ch: " ", timeSec: b[0].timeSec })
  for (const timed of b) {
    const tail = out[out.length - 1]
    if (BLANK.test(timed.ch) && tail && BLANK.test(tail.ch)) continue
    out.push(timed)
  }
  return out
}
