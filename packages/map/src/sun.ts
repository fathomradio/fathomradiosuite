/**
 * Sunrise, sunset and twilight times for a position, and upcoming greyline
 * windows between two positions. Everything is computed offline from the
 * solar model in `geo.ts`. Nothing here touches the network.
 *
 * Times are found numerically, by sampling the sun's elevation and bisecting
 * each crossing, so polar day, polar night and the days on either side of
 * them need no special formula: a level the sun never crosses is reported as
 * always above or always below.
 */

import { solarElevation, type LatLon } from "./geo.ts"

/** Sun elevation, degrees, for each event. */
export const SUN_LEVELS = {
  /** Upper limb on the horizon, with standard refraction. */
  sunrise: -0.833,
  civil: -6,
  nautical: -12,
  astronomical: -18,
} as const

export type SunLevel = keyof typeof SUN_LEVELS

/** When the sun crosses one level during a solar day. */
export interface SunCrossing {
  /** Elevation of this level, degrees. */
  elevation: number
  /** The sun rises through the level. Absent when it does not that day. */
  rise?: Date
  /** The sun sets through the level. Absent when it does not that day. */
  set?: Date
  /**
   * `crosses` when there is a rise or a set. `above` when the sun stays above
   * the level all day (polar day for sunrise), `below` when it stays below
   * (polar night for sunrise).
   */
  state: "crosses" | "above" | "below"
}

export interface SunTimes {
  /** Local solar noon: the sun's highest point in the day searched. */
  noon: Date
  /** Sun elevation at solar noon, degrees. */
  noonElevation: number
  /** Start of the 24-hour window searched, solar noon minus 12 hours. */
  from: Date
  /** End of the window searched. */
  to: Date
  sunrise: SunCrossing
  civil: SunCrossing
  nautical: SunCrossing
  astronomical: SunCrossing
}

const MINUTE = 60_000
const HOUR = 60 * MINUTE
const DAY = 24 * HOUR
const SAMPLE = 10 * MINUTE
/** Bisection stops at this width. */
const RESOLUTION = 1_000

/**
 * Sun times for `p` on the solar day whose noon falls nearest to 12:00 local
 * mean time on the UTC calendar date of `date`. East of about 172° a sunrise
 * can fall on the previous UTC date, and west of about −172° a sunset on the
 * next, just as a local clock would show them.
 *
 * @throws RangeError when `date` or `p` is not valid.
 */
export function sunTimes(p: LatLon, date: Date): SunTimes {
  checkPosition(p)
  const ms = date.getTime()
  if (!Number.isFinite(ms)) throw new RangeError("invalid date")
  const midnight = Math.floor(ms / DAY) * DAY
  // 12:00 local mean time, then the true transit within an hour of it.
  const guess = midnight + 12 * HOUR - (p.lon / 15) * HOUR
  const noonMs = solarNoonNear(p, guess)
  const from = noonMs - 12 * HOUR
  const to = noonMs + 12 * HOUR
  const samples: { t: number; e: number }[] = []
  for (let t = from; t <= to; t += SAMPLE) samples.push({ t, e: solarElevation(p, new Date(t)) })
  const crossing = (level: number): SunCrossing => crossingsAt(p, samples, level)
  return {
    noon: new Date(noonMs),
    noonElevation: solarElevation(p, new Date(noonMs)),
    from: new Date(from),
    to: new Date(to),
    sunrise: crossing(SUN_LEVELS.sunrise),
    civil: crossing(SUN_LEVELS.civil),
    nautical: crossing(SUN_LEVELS.nautical),
    astronomical: crossing(SUN_LEVELS.astronomical),
  }
}

/** Sun times for each of `days` consecutive UTC dates starting at `start`. */
export function sunTimesForDays(p: LatLon, start: Date, days: number): SunTimes[] {
  const out: SunTimes[] = []
  const n = Math.max(0, Math.floor(days))
  for (let i = 0; i < n; i++) out.push(sunTimes(p, new Date(start.getTime() + i * DAY)))
  return out
}

function solarNoonNear(p: LatLon, guess: number): number {
  // The equation of time stays within about 17 minutes, so the transit is
  // inside this window. Golden-section search for the highest elevation.
  let a = guess - HOUR
  let b = guess + HOUR
  const ratio = (Math.sqrt(5) - 1) / 2
  const f = (t: number) => solarElevation(p, new Date(t))
  let c = b - ratio * (b - a)
  let d = a + ratio * (b - a)
  let fc = f(c)
  let fd = f(d)
  while (b - a > RESOLUTION) {
    if (fc > fd) {
      b = d
      d = c
      fd = fc
      c = b - ratio * (b - a)
      fc = f(c)
    } else {
      a = c
      c = d
      fc = fd
      d = a + ratio * (b - a)
      fd = f(d)
    }
  }
  return Math.round((a + b) / 2)
}

function crossingsAt(p: LatLon, samples: readonly { t: number; e: number }[], level: number): SunCrossing {
  let rise: Date | undefined
  let set: Date | undefined
  for (let i = 1; i < samples.length; i++) {
    const before = samples[i - 1]
    const after = samples[i]
    const wasAbove = before.e > level
    const isAbove = after.e > level
    if (wasAbove === isAbove) continue
    const t = bisect(p, before.t, after.t, level, wasAbove)
    if (isAbove && !rise) rise = new Date(t)
    if (!isAbove && !set) set = new Date(t)
  }
  if (rise || set) return { elevation: level, rise, set, state: "crosses" }
  return { elevation: level, state: samples[0].e > level ? "above" : "below" }
}

function bisect(p: LatLon, lo: number, hi: number, level: number, loAbove: boolean): number {
  let a = lo
  let b = hi
  while (b - a > RESOLUTION) {
    const mid = (a + b) / 2
    if (solarElevation(p, new Date(mid)) > level === loAbove) a = mid
    else b = mid
  }
  return Math.round((a + b) / 2)
}

/**
 * Sun elevation band, degrees, that counts as the greyline. The default puts
 * the sun within 6° of the horizon on either side: civil twilight below it,
 * and the equally low sun just after sunrise or before sunset above it. A
 * band that reaches above the horizon is what lets a sunrise at one end
 * overlap a sunset at the other.
 */
export interface GreylineBand {
  /** Lowest elevation. Default −6, the end of civil twilight. */
  min: number
  /** Highest elevation. Default +6. */
  max: number
}

export const DEFAULT_GREYLINE_BAND: GreylineBand = { min: -6, max: 6 }

/** Whether the sun is rising or setting at one end of a path. */
export type SunPhase = "dawn" | "dusk"

/** A time when both ends of a path are in the greyline band. */
export interface GreylineWindow {
  start: Date
  end: Date
  /** Phase at the first position at the middle of the window. */
  fromPhase: SunPhase
  /** Phase at the second position at the middle of the window. */
  toPhase: SunPhase
  /** The window was already open when the search began. */
  openAtStart: boolean
  /** The window was still open when the search ended. */
  openAtEnd: boolean
}

export interface GreylineOptions {
  /** Days to look ahead from `start`. Default 1, at most 60. */
  days?: number
  band?: GreylineBand
  /** Sampling step in minutes before refinement. Default 2. */
  stepMinutes?: number
}

/**
 * Upcoming windows when both `a` and `b` have the sun inside the greyline
 * band, from `start` for `options.days` days. Edges are refined to a second.
 * A window shorter than the sampling step can be missed.
 *
 * @throws RangeError when a position, the date or the band is not valid.
 */
export function greylineWindows(a: LatLon, b: LatLon, start: Date, options: GreylineOptions = {}): GreylineWindow[] {
  checkPosition(a)
  checkPosition(b)
  const from = start.getTime()
  if (!Number.isFinite(from)) throw new RangeError("invalid date")
  const band = options.band ?? DEFAULT_GREYLINE_BAND
  if (!(band.min < band.max) || band.min < -90 || band.max > 90) throw new RangeError("invalid greyline band")
  const days = Math.min(60, Math.max(0, options.days ?? 1))
  const step = Math.max(0.25, options.stepMinutes ?? 2) * MINUTE
  const to = from + days * DAY
  const inBand = (t: number) => bothInBand(a, b, t, band)

  const windows: GreylineWindow[] = []
  let open: number | undefined
  let openAtStart = false
  let prevT = from
  let prevIn = inBand(from)
  if (prevIn) {
    open = from
    openAtStart = true
  }
  for (let t = Math.min(from + step, to); prevT < to; t = Math.min(t + step, to)) {
    const now = inBand(t)
    if (now !== prevIn) {
      const edge = refine(inBand, prevT, t, prevIn)
      if (now) {
        open = edge
        openAtStart = false
      } else if (open !== undefined) {
        windows.push(makeWindow(a, b, open, edge, openAtStart, false))
        open = undefined
      }
    }
    prevT = t
    prevIn = now
  }
  if (open !== undefined) windows.push(makeWindow(a, b, open, to, openAtStart, true))
  return windows
}

function bothInBand(a: LatLon, b: LatLon, t: number, band: GreylineBand): boolean {
  const when = new Date(t)
  const ea = solarElevation(a, when)
  if (ea < band.min || ea > band.max) return false
  const eb = solarElevation(b, when)
  return eb >= band.min && eb <= band.max
}

function refine(test: (t: number) => boolean, lo: number, hi: number, loValue: boolean): number {
  let a = lo
  let b = hi
  while (b - a > RESOLUTION) {
    const mid = (a + b) / 2
    if (test(mid) === loValue) a = mid
    else b = mid
  }
  // Report the first instant inside the window for an opening edge and the
  // last instant inside it for a closing edge.
  return Math.round(loValue ? a : b)
}

function makeWindow(a: LatLon, b: LatLon, start: number, end: number, openAtStart: boolean, openAtEnd: boolean): GreylineWindow {
  const mid = (start + end) / 2
  return {
    start: new Date(start),
    end: new Date(end),
    fromPhase: phase(a, mid),
    toPhase: phase(b, mid),
    openAtStart,
    openAtEnd,
  }
}

/** `dawn` when the sun is climbing at `p` at instant `t`, else `dusk`. */
export function sunPhase(p: LatLon, utc: Date): SunPhase {
  return phase(p, utc.getTime())
}

function phase(p: LatLon, t: number): SunPhase {
  const before = solarElevation(p, new Date(t - MINUTE))
  const after = solarElevation(p, new Date(t + MINUTE))
  return after >= before ? "dawn" : "dusk"
}

function checkPosition(p: LatLon): void {
  if (!p || !Number.isFinite(p.lat) || !Number.isFinite(p.lon) || Math.abs(p.lat) > 90) {
    throw new RangeError("invalid position")
  }
}

/**
 * `HH:MM UTC`, with the UTC date added when it differs from the date of
 * `day`, so a sunrise that falls on the previous UTC date is not misread.
 */
export function formatUtcTime(when: Date, day?: Date): string {
  const hhmm = when.toISOString().slice(11, 16)
  const date = when.toISOString().slice(0, 10)
  if (day && day.toISOString().slice(0, 10) !== date) return `${date} ${hhmm} UTC`
  return `${hhmm} UTC`
}

/** One line for a level: rise and set times, or why there are none. */
export function describeCrossing(crossing: SunCrossing, level: SunLevel, day?: Date): string {
  if (crossing.state === "above") return level === "sunrise" ? "Sun up all day" : "Sun stays above this level"
  if (crossing.state === "below") return level === "sunrise" ? "Sun down all day" : "Sun stays below this level"
  const rise = crossing.rise ? formatUtcTime(crossing.rise, day) : "none"
  const set = crossing.set ? formatUtcTime(crossing.set, day) : "none"
  return `${rise} – ${set}`
}

/** One line for a greyline window, naming the phase at each end. */
export function describeWindow(window: GreylineWindow, day?: Date): string {
  const span = `${formatUtcTime(window.start, day)} – ${formatUtcTime(window.end, day)}`
  const open = window.openAtStart ? " (already open)" : ""
  return `${span}${open}: ${window.fromPhase} here, ${window.toPhase} there`
}
