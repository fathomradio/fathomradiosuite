// Going round the stations that the spot list ranks, one after the other, and
// waiting where one of them is decoded. It only receives. A press starts it,
// and it ends when anyone turns the dial or anything transmits.

import { modeGroup, type EarReport, type SpotRow } from "./bus.ts"
import type { RosterRow } from "./rules.ts"
import { radioTarget } from "./tuning.ts"

export const DWELLS = [5, 10, 15, 30, 60] as const
/** Seconds to wait at a decoded station, or 0 until the operator goes on. */
export const HOLDS = [0, 15, 30, 60, 120] as const
export type ScanSettings = { dwellS: number; holdS: number; /** Only what the log needs or a watch names. */ needed: boolean; /** Only what the own receivers heard lately. */ heard: boolean; /** Leave out where the other receivers hear nothing now. */ silent: boolean }
export const USUAL_SCAN: ScanSettings = { dwellS: 10, holdS: 0, needed: true, heard: false, silent: true }

const KEY = "fathomlogger.spots.scan"
export function readScan(store: Pick<Storage, "getItem">): ScanSettings {
  try {
    const saved = JSON.parse(store.getItem(KEY) ?? "null") as Partial<ScanSettings> | null
    return {
      dwellS: DWELLS.find((s) => s === saved?.dwellS) ?? USUAL_SCAN.dwellS,
      holdS: HOLDS.find((s) => s === saved?.holdS) ?? USUAL_SCAN.holdS,
      needed: saved?.needed !== false,
      heard: saved?.heard === true,
      silent: saved?.silent !== false,
    }
  } catch {
    return USUAL_SCAN
  }
}
export const saveScan = (store: Pick<Storage, "setItem">, settings: ScanSettings) => store.setItem(KEY, JSON.stringify(settings))

/** How far a radio may round the frequency it was given. */
const NEAR_HZ = 100
/** A radio that is not there after this long did not go. */
const ARRIVE_MS = 8_000
/** A decoded CW or phone signal this near to the dial is the one listened to. */
const HEAR_HZ = 1_500
/** Digital stations share a channel, which is one stop. */
const CHANNEL_HZ = 500
/** A digital period or two, so that one side of the contact is heard whole. */
const DIGITAL_PERIODS = 2
/** Weaker ones are left out. */
const WEAK_DB = -21

/** Where a spot is listened to. Stations on one digital channel share it. */
export function placeOf(s: SpotRow): string {
  const { freqHz } = radioTarget(s)
  return modeGroup(s.mode) === "Digital" ? `${s.mode} ${Math.round(freqHz / CHANNEL_HZ)}` : `${s.call} ${s.band ?? ""}`
}

/** Whether a receiver hears a signal at a spot now: true, false, or null when none listened there. One that hears it is enough. */
export function onAir(s: SpotRow, receivers: readonly EarReport[]): boolean | null {
  const there = receivers.flatMap((r) => r.signals.filter((g) => g.freqHz === s.freqHz && g.mode === s.mode))
  return there.length ? there.some((g) => g.snr !== null) : null
}

/** What the other receivers do for the round, or nothing without one. */
export function earsText(rows: readonly SpotRow[], receivers: readonly EarReport[]): string {
  if (!receivers.length) return ""
  const listened = rows.map((s) => onAir(s, receivers)).filter((on) => on !== null)
  const loud = listened.filter(Boolean).length
  return `${receivers.map((r) => r.name).join(", ")}: a signal at ${loud} of ${listened.length} stations`
}

/** The spots to go to, the best first. */
export function stops(rows: readonly RosterRow[], settings: ScanSettings, heardHere: (s: SpotRow) => boolean, receivers: readonly EarReport[] = []): RosterRow[] {
  const fits = rows.filter((s) => s.judged && s.judged.rank > 0 && s.judged.chance !== "poor" && s.trust !== "doubtful" && !s.movedTo
    && (s.decode === undefined || s.decode.snr > WEAK_DB)
    && (!settings.needed || s.needs.length > 0 || s.watched.length > 0 || s.exchange === "calling you")
    && (!settings.heard || heardHere(s))
    && (!settings.silent || onAir(s, receivers) !== false))
  const best = [...fits].sort((a, b) => b.judged!.rank - a.judged!.rank)
  const seen = new Set<string>()
  return best.filter((s) => !seen.has(placeOf(s)) && seen.add(placeOf(s)))
}

export type Scan = {
  phase: "going" | "listening" | "holding" | "busy"
  /** Where it is, and since when it is in this phase. */
  at: RosterRow
  freqHz: number
  since: number
  /** When the dial was there. */
  arrived: number
  /** The station decoded there. */
  found: string | null
  /** When each place was last visited. */
  visited: Map<string, number>
}

export type Seen = {
  now: number
  /** A fresh reading, or null. */
  dial: { freqHz: number } | null
  /** All spots shown, and the ones to go to. */
  rows: readonly RosterRow[]
  stops: readonly RosterRow[]
  /** The operator has something in the entry line. */
  entry: boolean
  /** Why it cannot go on, such as a transmission, or empty. */
  stop: string
  /** Scans on other radios. Each place is gone to by one of them at a time. */
  others?: readonly Scan[]
}
export type Step = { scan: Scan; tune?: RosterRow } | { end: string }

/** The place that was visited longest ago, and of those the best. */
function next(own: ReadonlyMap<string, number>, seen: Seen): Step {
  const others = seen.others ?? []
  const visited = new Map(own)
  for (const other of others) for (const [place, at] of other.visited) visited.set(place, Math.max(at, visited.get(place) ?? 0))
  const taken = new Set(others.map((s) => placeOf(s.at)))
  const to = seen.stops.filter((s) => !taken.has(placeOf(s))).reduce<RosterRow | null>((best, s) => (best === null || (visited.get(placeOf(s)) ?? 0) < (visited.get(placeOf(best)) ?? 0) ? s : best), null)
  if (!to) return { end: seen.stops.length ? "the other radio is at the only station left" : "no station is left to go to" }
  const after = new Map(visited).set(placeOf(to), seen.now)
  return { tune: to, scan: { phase: "going", at: to, freqHz: radioTarget(to).freqHz, since: seen.now, arrived: 0, found: null, visited: after } }
}

export function start(seen: Seen): Step {
  if (seen.stop) return { end: seen.stop }
  if (!seen.dial) return { end: "the radio is not responding" }
  if (seen.entry) return { end: "finish or clear the entry line first" }
  return next(new Map(), seen)
}

/** On to the next one, when the operator says so. */
export const goOn = (scan: Scan, seen: Seen): Step => (seen.stop ? { end: seen.stop } : next(scan.visited, seen))

/** A station of the list that the own receivers decoded here since the dial came. */
function decodedHere(scan: Scan, rows: readonly RosterRow[], wanted: ReadonlySet<string>): string | null {
  const digital = modeGroup(scan.at.mode) === "Digital"
  const here = rows.filter((s) => s.sources.includes("suite") && (s.ages?.suite ?? s.heardMs) > scan.arrived && s.trust !== "doubtful"
    && (digital ? placeOf(s) === placeOf(scan.at) : modeGroup(s.mode) !== "Digital" && Math.abs(radioTarget(s).freqHz - scan.freqHz) <= HEAR_HZ))
  // Another station on the channel holds it only when it is worth a stop itself.
  return (here.find((s) => s.call === scan.at.call) ?? here.find((s) => wanted.has(s.call) || (digital && !s.dupe && (s.needs.length > 0 || s.watched.length > 0))))?.call ?? null
}

const worked = (rows: readonly RosterRow[], call: string, band: string | null) => rows.some((s) => s.call === call && s.band === band && s.dupe)

export function step(scan: Scan, settings: ScanSettings, seen: Seen): Step {
  const { now, dial } = seen
  if (seen.stop) return { end: seen.stop }
  const there = dial !== null && Math.abs(dial.freqHz - scan.freqHz) <= NEAR_HZ
  if (scan.phase === "going") {
    if (there) return { scan: { ...scan, phase: "listening", since: now, arrived: now } }
    return now - scan.since > ARRIVE_MS ? { end: "the radio did not change frequency" } : { scan }
  }
  if (!dial) return { end: "the radio is not responding" }
  if (!there) return { end: "the radio was tuned by hand" }
  // With a call in the entry line it waits, and goes on when that is logged or cleared.
  if (seen.entry) return scan.phase === "busy" ? { scan } : { scan: { ...scan, phase: "busy", since: now } }
  if (scan.phase === "busy") return next(scan.visited, seen)
  if (scan.phase === "holding") {
    const over = settings.holdS > 0 && now - scan.since >= settings.holdS * 1000
    return over || worked(seen.rows, scan.found!, scan.at.band) ? next(scan.visited, seen) : { scan }
  }
  const found = decodedHere(scan, seen.rows, new Set(seen.stops.map((s) => s.call)))
  if (found) return { scan: { ...scan, phase: "holding", since: now, found } }
  const least = modeGroup(scan.at.mode) === "Digital" ? DIGITAL_PERIODS * (scan.at.periodS || 15) : 0
  if (now - scan.since < Math.max(settings.dwellS, least) * 1000) return { scan }
  const on = next(scan.visited, seen)
  // With the others taken by another radio it listens here once more.
  return "end" in on && seen.stops.length > 0 ? { scan: { ...scan, since: now } } : on
}

/** What it does now, in words. */
export function scanText(scan: Scan): string {
  const where = `${scan.at.call}, ${scan.at.mhz} ${scan.at.mode}`.trim()
  switch (scan.phase) {
    case "going": return `Going to ${where}`
    case "listening": return `Listening for ${where}`
    case "busy": return `Waiting at ${where} until the entry line is logged or cleared`
    case "holding": return `Heard ${scan.found}. Waiting on ${scan.at.mhz}`
  }
}
