// A long recording is decoded in overlapping slices. Each slice reads the
// seconds it shares with the one before from the start again, so the two
// copies are joined where both of them pause, at a word gap when there is one.

import { appendChars, joinChars, trimChars } from "./timed-copy.ts"
import type { Channel, Spot, TimedChar } from "./types"

/** Channels this close together are the same station. */
const SAME_STATION_HZ = 30
/** A slice's first and last seconds can hold half a character, so the seam stays clear of them. */
const EDGE_SEC = 1
/** Two readings of one character are stamped within this of each other. */
const AGREE_SEC = 0.25

type Station = Channel & {
  /** The slice this station was last heard in. */
  slice: number
  /** The copy before the last slice was added, and what that slice added to it. */
  before: string
  added: string
}

/**
 * Where each slice starts. They share `overlap` frames, and the last one is
 * moved back to full length: a few seconds of slow sending are too little to
 * read on their own.
 */
export function sliceStarts(frames: number, length: number, overlap: number): number[] {
  if (frames <= 0) return []
  const step = Math.max(1, length - overlap)
  const starts = [0]
  while (starts[starts.length - 1] + length < frames) {
    starts.push(Math.min(starts[starts.length - 1] + step, frames - length))
  }
  return starts
}

const blank = (timed: TimedChar) => /^\s$/.test(timed.ch)

/** Where to cut two copies of `from`–`to`: the time, and whether a word ends there. */
export function seam(before: TimedChar[], after: TimedChar[], from: number, to: number): { at: number; word: boolean } {
  const middle = (from + to) / 2
  const lettersOf = (chars: TimedChar[]) => chars.filter((timed) => !blank(timed))
  const a = lettersOf(before)
  const b = lettersOf(after)
  // Where only one copy heard anything, keep all of that one.
  if (!a.some((timed) => timed.timeSec >= from)) return { at: from - EDGE_SEC, word: true }
  if (!b.some((timed) => timed.timeSec <= to)) return { at: to + EDGE_SEC, word: true }
  // Cut just ahead of a character both copies have, so neither loses it.
  let best: { at: number; word: boolean; cost: number } | undefined
  for (const mark of b) {
    if (mark.timeSec < from || mark.timeSec > to) continue
    const twin = a.find((timed) => timed.ch === mark.ch && Math.abs(timed.timeSec - mark.timeSec) <= AGREE_SEC)
    if (!twin) continue
    const word = startsWord(after, mark) && startsWord(before, twin)
    // Any word gap in reach beats a cut inside a word.
    const cost = Math.abs(mark.timeSec - middle) + (word ? 0 : to - from)
    if (!best || cost < best.cost) best = { at: Math.min(mark.timeSec, twin.timeSec) - 0.01, word, cost }
  }
  if (best) return { at: best.at, word: best.word }
  // The copies agree on nothing here.
  return { at: middle, word: true }
}

function startsWord(chars: TimedChar[], letter: TimedChar): boolean {
  const at = chars.indexOf(letter)
  return at <= 0 || blank(chars[at - 1])
}

/** The copy so far, one slice after another. */
export class SliceCopy {
  private stations: Station[] = []
  private slice = 0
  private end = 0

  /** Add a slice that starts `startSec` into the recording. Its characters are timed from its own start. */
  add(channels: Channel[], startSec: number, endSec: number): Channel[] {
    this.slice += 1
    const from = startSec + EDGE_SEC
    const to = this.end - EDGE_SEC
    const own = this.pair(channels)
    for (const channel of channels) {
      const chars = channel.chars?.map((timed) => ({ ch: timed.ch, timeSec: timed.timeSec + startSec }))
      const known = own.get(channel)
      if (!known) {
        // A station first heard in this slice was not in the shared part before it.
        const text = chars?.length ? joinChars(trimChars(chars)) : channel.text.trim()
        if (!text) continue
        const copy = chars?.length ? trimChars(chars) : undefined
        this.stations.push({ ...channel, text, chars: copy, callsigns: [...channel.callsigns], slice: this.slice, before: "", added: text })
        continue
      }
      known.before = known.text
      known.added = this.join(known, channel, chars, from, to)
      known.frequencyHz = channel.frequencyHz
      known.wpm = channel.wpm || known.wpm
      known.snrDb = Math.max(known.snrDb, channel.snrDb)
      known.callsigns = [...new Set([...known.callsigns, ...channel.callsigns])]
      known.slice = this.slice
    }
    this.end = endSec
    return this.stations.map((station, index) => {
      const { slice: _slice, before: _before, added: _added, ...channel } = station
      return { ...channel, id: index + 1 }
    })
  }

  /** The station each channel belongs to. The closest are paired first, so neither of two stations side by side takes the other's copy. */
  private pair(channels: Channel[]): Map<Channel, Station> {
    const apart = (a: Channel, b: Channel) => Math.abs(a.frequencyHz - b.frequencyHz)
    const pairs = channels
      .flatMap((channel) => this.stations.map((station) => ({ channel, station, hz: apart(channel, station) })))
      .filter((pair) => pair.hz < SAME_STATION_HZ)
      .sort((a, b) => a.hz - b.hz)
    const own = new Map<Channel, Station>()
    const taken = new Set<Station>()
    for (const { channel, station } of pairs) {
      if (own.has(channel) || taken.has(station)) continue
      own.set(channel, station)
      taken.add(station)
    }
    return own
  }

  private join(known: Station, channel: Channel, chars: TimedChar[] | undefined, from: number, to: number): string {
    if (!known.chars || !chars) {
      const text = channel.text.trim()
      if (!text || known.text.endsWith(text)) return ""
      known.text = `${known.text} ${text}`.trim()
      known.chars = undefined
      return text
    }
    let earlier = known.chars
    let later = chars
    let word = true
    if (to > from) {
      const cut = seam(earlier, later, from, to)
      earlier = earlier.filter((timed) => timed.timeSec < cut.at)
      later = later.filter((timed) => timed.timeSec >= cut.at)
      word = cut.word
    }
    earlier = trimChars(earlier)
    later = trimChars(later)
    known.chars = word ? appendChars(earlier, later) : [...earlier, ...later]
    known.text = joinChars(known.chars)
    return joinChars(later)
  }

  /**
   * The last slice's spots, without sendings the slice before already
   * counted: a call in the seconds two slices share was sent once.
   */
  fresh(spots: Spot[]): Spot[] {
    return spots.flatMap((spot) => {
      const apart = (item: Station) => Math.abs(item.frequencyHz - spot.frequencyHz)
      const [station] = this.stations
        .filter((item) => item.slice === this.slice && item.before && apart(item) < SAME_STATION_HZ)
        .sort((a, b) => apart(a) - apart(b))
      if (!station) return [spot]
      const had = sendings(station.before, spot.callsign)
      if (had > 0 && sendings(station.text, spot.callsign) <= had) return []
      return [{ ...spot, text: station.added }]
    })
  }
}

function sendings(text: string, call: string): number {
  return text.split(/\s+/).filter((word) => word === call).length
}
