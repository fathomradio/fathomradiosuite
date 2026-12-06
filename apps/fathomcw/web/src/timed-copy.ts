// Offline copy is decoded in overlapping chunks. These keep each character's
// time (seconds from the start of the recording) through the stitching, so
// playback can show how far the copy has got.

import type { Channel, TimedChar } from "./types"

const BLANK = /^[ \t]$/

export function joinChars(chars: TimedChar[]): string {
  return chars.map((timed) => timed.ch).join("")
}

/** The characters heard between `fromSec` and `toSec` of a chunk, moved to recording time. */
export function charsBetween(chars: TimedChar[], fromSec: number, toSec: number, chunkStartSec: number): TimedChar[] {
  return chars
    .filter((timed) => timed.timeSec >= fromSec && timed.timeSec < toSec)
    .map((timed) => ({ ch: timed.ch, timeSec: timed.timeSec + chunkStartSec }))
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

/** Adds one chunk's channels to the copy so far. Channels within 80 Hz are the same station. */
export function mergeChannels(current: Channel[], incoming: Channel[]): Channel[] {
  const next = current.map((channel) => ({
    ...channel,
    callsigns: [...channel.callsigns],
    chars: channel.chars ? [...channel.chars] : undefined,
  }))
  for (const channel of incoming) {
    const timed = channel.chars && channel.chars.length ? trimChars(channel.chars) : undefined
    const text = timed ? joinChars(timed) : channel.text.trim()
    if (!text) continue
    const match = next.find((item) => Math.abs(item.frequencyHz - channel.frequencyHz) < 80)
    if (!match) {
      next.push({ ...channel, text, chars: timed, callsigns: [...channel.callsigns] })
      continue
    }
    if (!match.text.endsWith(text)) {
      if (match.chars && timed && joinChars(match.chars) === match.text) {
        match.chars = appendChars(match.chars, timed)
        match.text = joinChars(match.chars)
      } else {
        const gap = match.text && text && !match.text.endsWith(" ") && !text.startsWith(" ") ? " " : ""
        match.text = `${match.text}${gap}${text}`.replace(/[ \t]{2,}/g, " ")
        match.chars = undefined
      }
    }
    match.wpm = channel.wpm || match.wpm
    match.snrDb = Math.max(match.snrDb, channel.snrDb)
    match.callsigns = [...new Set([...match.callsigns, ...channel.callsigns])]
  }
  return next.map((channel, index) => ({ ...channel, id: index + 1 }))
}
