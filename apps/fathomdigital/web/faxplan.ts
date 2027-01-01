// The plan for weather charts: which come next, on which frequency each is
// most likely heard, and tuning the radio in time for them.

import { path, destination, solarElevation, type LatLon } from "@fathom/map/geo"
import { FAX_STATIONS, type FaxStation } from "./faxes.ts"

/** A receiver in upper sideband shows black at 1500 Hz and white at 2300 Hz this far below. */
export const BELOW_HZ = 1900
const DAY_MS = 86_400_000
const minutes = (hhmm: string) => Number(hhmm.slice(0, 2)) * 60 + Number(hhmm.slice(2, 4))

export interface Coming {
  /** `JMH 0240`, and the same every day. */
  id: string
  station: FaxStation
  title: string
  startMs: number
}

const TABLE = FAX_STATIONS.flatMap((station) =>
  station.charts.trim().split("\n").map((line) => ({ id: `${station.call} ${line.slice(0, 4)}`, station, title: line.slice(5), minute: minutes(line) })))

export const isChart = (id: unknown): id is string => TABLE.some((c) => c.id === id)

/** Every chart once, from the one that starts next after `now`. */
export function coming(now: number): Coming[] {
  const day = Math.floor(now / DAY_MS) * DAY_MS
  return TABLE.map(({ id, station, title, minute }) => {
    const today = day + minute * 60_000
    return { id, station, title, startMs: today >= now ? today : today + DAY_MS }
  }).sort((a, b) => a.startMs - b.startMs || a.id.localeCompare(b.id))
}

/** The assigned frequencies a station uses at that time, in hertz. */
export function onAir(station: FaxStation, ms: number): number[] {
  const now = Math.floor(ms / 60_000) % 1440
  return station.khz.filter(([, from, to]) => {
    if (!from || !to) return true
    const [a, b] = [minutes(from), minutes(to)]
    return a < b ? now >= a && now < b : now >= a || now < b
  }).map(([khz]) => khz * 1000)
}

/**
 * Who sends on a frequency, by the published schedule: `NMF Boston, by the
 * schedule`, and the title of a chart that starts within four minutes of `ms`.
 * Undefined when no station or more than one has it then. The chart itself is not read.
 */
export function sender(dialHz: number, ms: number): string | undefined {
  const [one, other] = FAX_STATIONS.filter((s) => onAir(s, ms).some((hz) => Math.abs(dialOf(hz) - dialHz) <= 200))
  if (!one || other) return undefined
  const off = (c: Coming) => Math.min(Math.abs(c.startMs - ms), Math.abs(c.startMs - DAY_MS - ms))
  const near = coming(ms).filter((c) => c.station === one && off(c) <= 4 * 60_000).sort((a, b) => off(a) - off(b))[0]
  return `${one.call} ${one.name}${near ? `, ${near.title}` : ""}, by the schedule`
}

export type Chance = "good" | "fair" | "poor"
export interface Way {
  hz: number
  chance: Chance
  /** Higher is better. Only for comparing. */
  score: number
}

/**
 * The smoothed sunspot number that NOAA's Space Weather Prediction Center
 * predicted on 2027-01-01, for the first of January and July of each year.
 */
const SUNSPOTS: [year: number, number: number][] = [[2026.5, 82], [2027, 81], [2027.5, 74], [2028, 58], [2028.5, 44], [2029, 33], [2029.5, 24], [2030, 17], [2030.5, 11]]

/** That number on a day, between the ones above. Before and after them it stays. */
export function sunspots(ms: number): number {
  const year = 1970 + ms / (365.2425 * DAY_MS)
  const at = SUNSPOTS.findIndex(([y]) => y > year)
  if (at < 1) return SUNSPOTS.at(at)![1]
  const [[y0, n0], [y1, n1]] = [SUNSPOTS[at - 1]!, SUNSPOTS[at]!]
  return n0 + ((n1 - n0) * (year - y0)) / (y1 - y0)
}

/**
 * How likely a frequency gets through, from the length of the path, the sun
 * over it and the solar cycle. This is a rule of thumb and no forecast: it
 * knows nothing of storms, the noise here or the antennas.
 *
 * Each hop is up to 3500 km. The ionosphere above its middle bends back
 * frequencies up to a few megahertz straight up, more with the sun, and up to
 * three times that at a slant. In the maps of ITU-R P.1239 the highest that is
 * bent back at a slant is about half as high again at 100 sunspots as at none;
 * the numbers below are for 70. By day the layers below take away the low ones.
 */
export function way(hz: number, from: LatLon, to: LatLon, ms: number): Way {
  const { distanceKm: km, bearing = 0 } = path(from, to)
  const mhz = hz / 1e6
  // The ground wave.
  if (km < 300) return { hz, chance: "good", score: 1 - mhz / 100 }
  const hops = Math.ceil(km / 3500)
  const hop = km / hops
  // Half a hop along the ground against a layer 300 km up.
  const slant = Math.min(3.2, Math.hypot(1, hop / 2 / 300) / (1 + hop / 14_000))
  const cycle = (1 + sunspots(ms) / 200) / 1.35
  let [highest, lowest] = [99, 0]
  for (let n = 0; n < hops; n++) {
    const sun = Math.max(0, Math.sin((solarElevation(destination(from, bearing, hop * (n + 0.5)), new Date(ms)) * Math.PI) / 180))
    highest = Math.min(highest, (4 + 5 * Math.sqrt(sun)) * cycle * slant)
    lowest = Math.max(lowest, 1.5 + 5 * sun * Math.min(1, hop / 2000))
  }
  // Best a little below the highest that is bent back.
  const part = mhz / highest
  const score = (part > 1 ? 1 - 4 * (part - 1) : part > 0.85 ? 1 : 0.4 + 0.6 * (part / 0.85)) - Math.max(0, (lowest * Math.sqrt(hops) - mhz) / 5) - 0.12 * (hops - 1)
  return { hz, score, chance: score > 0.65 ? "good" : score > 0.3 ? "fair" : "poor" }
}

/** The frequencies of a station, best first. Without a place of our own they stay in order. */
export function ways(station: FaxStation, here: LatLon | undefined, ms: number, failed: Record<number, number> = {}): Way[] {
  const all = onAir(station, ms).map((hz): Way => (here ? way(hz, station.place, here, ms) : { hz, chance: "fair", score: 0 }))
  // One where nothing came lately comes after the others.
  return all.sort((a, b) => (failed[a.hz] ?? 0) - (failed[b.hz] ?? 0) || b.score - a.score)
}

/** Tuned this long before a chart starts, and waiting so long for it. */
export const EARLY_MS = 30_000
export const LATE_MS = 150_000
/** The radio has this long to get there. */
const REACH_MS = 5_000

export interface Job {
  chart: Coming
  hz: number
  /** The radio got there. Before, it may still show the old place. */
  there: boolean
  askedMs: number
  /** It began. */
  began: boolean
}

export interface Follow {
  job: Job | null
  /** How often nothing came on a frequency since something did. */
  failed: Record<number, number>
  /** Charts that are over or were not heard, with their start. */
  done: string[]
  /** What came of the last ones, newest first. */
  log: { atMs: number; text: string }[]
  /** Why it ended by itself. */
  ended: string | null
}

export const FRESH: Follow = { job: null, failed: {}, done: [], log: [], ended: null }

export interface Now {
  ms: number
  picks: string[]
  here: LatLon | undefined
  /** The dial, or null when the radio does not answer. */
  dialHz: number | null
  /** The newest chart began at this time, and whether it is still coming in. */
  chart: { atMs: number; open: boolean } | null
}

export const dialOf = (hz: number) => hz - BELOW_HZ
const near = (a: number, b: number) => Math.abs(a - b) < 100
const keyOf = (c: Coming) => `${c.id} ${c.startMs}`
const said = (f: Follow, atMs: number, text: string): Follow => ({ ...f, log: [{ atMs, text }, ...f.log].slice(0, 12) })
const over = (f: Follow): Follow => ({ ...f, done: f.job ? [keyOf(f.job.chart), ...f.done].slice(0, 50) : f.done, job: null })

/** One look at the plan, about once a second. `tune` is where the dial should go now. */
export function follow(f: Follow, now: Now): { next: Follow; tune: number | null } {
  if (f.ended) return { next: f, tune: null }
  const stay = (next: Follow) => ({ next, tune: null })
  const job = f.job
  if (job) {
    const { chart, hz } = job
    const name = `${chart.station.name} ${chart.title}`
    if (now.dialHz !== null) {
      const at = near(now.dialHz, dialOf(hz))
      if (at && !job.there) return stay({ ...f, job: { ...job, there: true } })
      // The operator has the radio now.
      if (!at && job.there) return stay({ ...over(f), ended: "Stopped, because the radio was tuned" })
    }
    if (!job.there && now.ms - job.askedMs > REACH_MS) return stay(said(over(f), now.ms, `${name}: the radio did not tune there`))
    const began = job.began || (now.chart !== null && now.chart.atMs >= chart.startMs - EARLY_MS && now.chart.atMs <= chart.startMs + LATE_MS)
    if (began && !job.began) return stay({ ...f, failed: { ...f.failed, [hz]: 0 }, job: { ...job, began } })
    if (began && !now.chart?.open) return stay(said(over(f), now.ms, `${name}: received`))
    if (!began && now.ms > chart.startMs + LATE_MS) {
      return stay(said({ ...over(f), failed: { ...f.failed, [hz]: (f.failed[hz] ?? 0) + 1 } }, now.ms, `${name}: not heard on ${hz / 1000} kHz`))
    }
    return stay(f)
  }
  // Nothing is cut short for the plan.
  if (now.chart?.open || now.dialHz === null) return stay(f)
  const soon = coming(now.ms - 60_000)
    .filter((c) => c.startMs - EARLY_MS <= now.ms && now.picks.includes(c.id) && !f.done.includes(keyOf(c)))
    .flatMap((chart) => ways(chart.station, now.here, chart.startMs, f.failed).slice(0, 1).map((way) => ({ chart, way })))
  // Of several at once, the one with the best chance.
  const best = soon.sort((a, b) => (f.failed[a.way.hz] ?? 0) - (f.failed[b.way.hz] ?? 0) || b.way.score - a.way.score)[0]
  if (!best) return stay(f)
  return { next: { ...f, job: { chart: best.chart, hz: best.way.hz, there: false, askedMs: now.ms, began: false } }, tune: dialOf(best.way.hz) }
}
