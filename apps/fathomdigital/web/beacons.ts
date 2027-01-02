// WSPR: what a message says, how far it came, and the latest from each station
// on each band.

import { parseLocator, path, type LatLon } from "@fathom/map/geo"
import { bandOf, type BandName } from "@fathom/map/pins"
import type { Message } from "./api.ts"
import { length, type Units } from "./stations.ts"

/** The call, square and power in dBm of `K1ABC FN31 37`, `PJ4/K1ABC 37`, which has no square, or `<K1ABC> FN31AB 37`. */
export function beaconOf(text: string): { call: string; grid: string; dbm: number } | null {
  const [, call, grid, dbm] = /^(\S+) (?:([A-R]{2}[0-9]{2}(?:[A-X]{2})?) )?(\d+)$/.exec(text) ?? []
  return call && (grid || call.includes("/")) ? { call: call.replace(/^<(.+)>$/, "$1"), grid: grid ?? "", dbm: Number(dbm) } : null
}

/** Our own message. A call with an addition leaves no room for the square. */
export const ownBeacon = (call: string, grid: string, dbm: number): string =>
  [call.trim().toUpperCase(), ...(call.includes("/") ? [] : [grid.trim().slice(0, 4).toUpperCase()]), dbm].join(" ")

/** A call that was sent as a number, before it was heard in full. */
const UNKNOWN = "..."

/** `5 W`, `200 mW` */
export function wattsText(dbm: number): string {
  const mw = 10 ** (dbm / 10)
  const short = (n: number) => String(Number(n.toPrecision(n < 100 ? 1 : 2)))
  return mw < 995 ? `${short(mw)} mW` : mw < 995_000 ? `${short(mw / 1000)} W` : `${short(mw / 1e6)} kW`
}

/** From here to the middle of a square, such as `1203 km`. Null without a grid of our own. */
export function awayText(home: LatLon | undefined, grid: string, units: Units): string | null {
  const there = parseLocator(grid)?.center
  if (!home || !there) return null
  const { distanceKm } = path(home, there)
  // Two stations in one square can be 200 km apart.
  return distanceKm < 1 ? "here" : length(distanceKm, units)
}

/** The last time a station was heard on a band. */
export type Beacon = {
  call: string
  /** Null when the radio's dial was not known, or left the band meanwhile. */
  band: BandName | null
  grid: string
  dbm: number
  atMs: number
  hz: number
  snrDb: number
  dtS: number
  driftHz: number | null
  /** How often it was heard on this band, without a break of a day. */
  times: number
  /** From a recording or the test signals. Never kept. */
  trial?: boolean
}
export type Beacons = ReadonlyMap<string, Beacon>
export const NO_BEACONS: Beacons = new Map()

/** Where the dial stood, and since when. Null when it was not known. */
export type Dial = { hz: number | null; sinceMs: number }

/** The band the dial was on from `fromMs` to `toMs`, or null when it moved to another or was not known. */
export function bandThen(dials: Dial[], fromMs: number, toMs: number): BandName | null {
  const then = dials.filter((d, n) => d.sinceMs <= toMs && (dials[n + 1]?.sinceMs ?? Infinity) > fromMs)
  const bands = new Set(then.flatMap((d) => (d.hz === null ? [] : [bandOf(d.hz) ?? null])))
  return bands.size === 1 ? [...bands][0]! : null
}

const MOST = 2000
const KEEP_MS = 24 * 3_600_000

export function hearBeacons(all: Beacons, messages: Message[], atMs: number, band: BandName | null, trial: boolean): Beacons {
  const next = new Map(all)
  // The strongest last, should one be heard twice in a period.
  for (const m of [...messages].sort((a, b) => a.snr_db - b.snr_db)) {
    const said = beaconOf(m.text)
    if (!said || said.call === UNKNOWN) continue
    const key = [trial ? "trial" : "", said.call, band ?? ""].join(" ")
    const old = next.get(key)
    if (old && old.atMs > atMs) continue
    // The square can come in a message of its own, and more exactly.
    const grid = old?.grid.startsWith(said.grid) ? old.grid : said.grid
    next.delete(key)
    next.set(key, {
      ...said, grid, band, atMs, hz: m.freq_hz, snrDb: m.snr_db, dtS: m.dt_s, driftHz: m.drift_hz ?? null,
      times: (old?.times ?? 0) + (old?.atMs === atMs ? 0 : 1), ...(trial && { trial }),
    })
  }
  for (const key of next.keys()) {
    if (next.size <= MOST) break
    next.delete(key)
  }
  return next
}

/** The last heard first. Those of a day ago are left out. */
export const latest = (all: Beacons, now: number): Beacon[] =>
  [...all.values()].filter((b) => now - b.atMs <= KEEP_MS).sort((a, b) => b.atMs - a.atMs || a.call.localeCompare(b.call))

const KEY = "fathom.digital.beacons"

/** Keep what was heard on the air in the last day, on this computer only. */
export function saveBeacons(all: Beacons, now: number, store: Pick<Storage, "setItem"> = localStorage) {
  try {
    store.setItem(KEY, JSON.stringify([...all].filter(([, b]) => !b.trial && now - b.atMs <= KEEP_MS)))
  } catch {
    // No room. The list is still there until the program ends.
  }
}

const isBeacon = (v: unknown): v is Beacon => {
  const b = v as Beacon | null
  return typeof b === "object" && b !== null && typeof b.call === "string" && typeof b.grid === "string" && (b.band === null || typeof b.band === "string")
    && [b.dbm, b.atMs, b.hz, b.snrDb, b.dtS, b.times].every(Number.isFinite) && (b.driftHz === null || Number.isFinite(b.driftHz))
}

export function readBeacons(now: number, store: Pick<Storage, "getItem"> = localStorage): Beacons {
  let list: unknown
  try {
    list = JSON.parse(store.getItem(KEY) ?? "[]")
  } catch {
    return NO_BEACONS
  }
  return new Map((Array.isArray(list) ? list : []).filter((e): e is [string, Beacon] => Array.isArray(e) && typeof e[0] === "string" && isBeacon(e[1]) && now - e[1].atMs <= KEEP_MS))
}

/** One line to copy. */
export const beaconLine = (b: Beacon, home: LatLon | undefined, units: Units): string =>
  [new Date(b.atMs).toISOString().slice(0, 16).replace("T", " "), b.band ?? "", `${Math.round(b.snrDb)} dB`, b.driftHz === null ? "" : `${b.driftHz.toFixed(1)} Hz drift`, b.call, b.grid, wattsText(b.dbm), awayText(home, b.grid, units) ?? ""].filter(Boolean).join("  ")
