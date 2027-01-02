// The time signals of WWV and WWVH: what was heard last, and the search for
// the frequency on which they are strongest.

import type { Heard } from "./api.ts"

export type TimeSecond = Extract<Heard, { type: "time_second" }>

/** Where they send. WWVH leaves out the last two, and 25 MHz is an experiment. */
export const PLACES_HZ = [2.5e6, 5e6, 10e6, 15e6, 20e6, 25e6]
export const mhz = (hz: number) => `${hz / 1e6} MHz`

/** How long to listen to each. The ticks need five seconds to show, and are known to be missing after ten. */
export const LISTEN_MS = 12_000
/** The radio has this long to get there. */
export const REACH_MS = 4_000

export interface Found {
  hz: number
  /** Ticks above the noise. Null when there were none, or the radio did not get there. */
  db: number | null
  station: string | null
  /** Why there is no strength. */
  why: string | null
}

export interface Search {
  /** The dial now, or null when the radio does not answer. */
  dial(): { hz: number; mode: string } | null
  tune(hz: number, mode: string | null): Promise<void>
  /** The newest second heard at the present place. */
  heard(): TimeSecond | null
  forget(): void
  wait(ms: number): Promise<void>
  stopped(): boolean
  report(found: Found[], at: number | null): void
}

/** Strongest first. Those without a signal come last, lowest first. */
export const ranked = (found: Found[]) => [...found].sort((a, b) => (b.db ?? -99) - (a.db ?? -99) || a.hz - b.hz)

async function reach(s: Search, hz: number): Promise<boolean> {
  for (let ms = 0; ms < REACH_MS; ms += 250) {
    if (Math.abs((s.dial()?.hz ?? 0) - hz) < 100) return true
    if (s.stopped()) return false
    await s.wait(250)
  }
  return false
}

/**
 * Listen to each frequency, and stay on the best one. The dial goes back to
 * where it was when nothing is heard, when it is stopped, and when the radio
 * fails. Answers with what to tell the operator, or null when it was stopped.
 */
export async function search(s: Search): Promise<string | null> {
  const before = s.dial()
  if (!before) return "The radio is not responding"
  const found: Found[] = []
  let best: Found | undefined
  try {
    for (const hz of PLACES_HZ) {
      s.report(ranked(found), hz)
      await s.tune(hz, before.mode.toUpperCase() === "AM" ? null : "AM")
      const there = await reach(s, hz)
      s.forget()
      for (let ms = 0; there && ms < LISTEN_MS && !s.stopped(); ms += 250) {
        await s.wait(250)
        if (!s.dial()) throw "The radio is not responding"
        if (Math.abs(s.dial()!.hz - hz) >= 100) throw "The radio was tuned by hand"
      }
      if (s.stopped()) return null
      const second = s.heard()
      found.push({ hz, db: there ? second?.tick_db ?? null : null, station: second?.station ?? null, why: !there ? "The radio did not tune there" : second ? null : "No ticks" })
    }
    best = ranked(found)[0]
    if (best?.db == null) {
      best = undefined
      return "No time signal was heard. The radio is back on its old frequency."
    }
    await s.tune(best.hz, null)
    return `${best.station} is strongest on ${mhz(best.hz)}`
  } catch (e) {
    best = undefined
    // Whoever turned the dial wants it where it is.
    if (e === "The radio was tuned by hand") {
      best = found[0] ?? { hz: 0, db: null, station: null, why: null }
      return e
    }
    return `${String(e)}. The search ended.`
  } finally {
    s.report(ranked(found), null)
    if (!best) await s.tune(before.hz, before.mode).catch(() => {})
  }
}

/** `+0.12 s`, or in whole milliseconds when it is little. */
export function aheadText(ms: number): string {
  const size = Math.abs(ms)
  const text = size < 1000 ? `${Math.round(size)} ms` : `${(size / 1000).toFixed(size < 10_000 ? 1 : 0)} s`
  return Math.round(size) === 0 ? "right" : `${text} ${ms > 0 ? "ahead" : "behind"}`
}

/** This many readings, one a second, say how steady the clock's offset is. */
const LATELY = 30
const ENOUGH = 10

/** The newest readings of the offset. They start over when there is none, and when the clock was set. */
export function lately(before: number[], ahead: number | null): number[] {
  if (ahead === null) return []
  const last = before.at(-1)
  return last !== undefined && Math.abs(ahead - last) > 500 ? [ahead] : [...before, ahead].slice(-LATELY)
}

/** How far the last readings lie apart. The delay of the signal and the sound card is in all of them alike. */
export function steadyText(readings: number[]): string | null {
  if (readings.length < ENOUGH) return null
  const half = (Math.max(...readings) - Math.min(...readings)) / 2
  return `\u00b1${Math.max(1, Math.ceil(half))} ms in ${readings.length} s`
}

/** How far the receiver has come, for people. */
export function lockText(second: TimeSecond | null): string {
  if (!second) return "Listening for ticks"
  if (second.utc_ms !== null) return second.held ? "Time known. The code is weak, so the clock keeps counting" : "Time read from the code"
  return second.second === null ? "Ticks found. Looking for the start of the minute" : "Minute found. Reading the code"
}
