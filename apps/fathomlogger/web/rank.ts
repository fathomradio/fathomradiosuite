// Which station to try next: what it is worth, how likely it is to hear this
// station, and how many others call it. These are estimates by simple rules
// from the spots alone, and each one says its reasons. Nothing here tunes,
// drafts, transmits or logs.

import { everNew } from "./alerts.ts"
import { modeGroup, type SpotRow } from "./bus.ts"
import { reachText } from "./reach.ts"
import { isBeacon, type RosterRow } from "./rules.ts"

const MIN = 60_000
/** What the own receiver heard this lately says what it hears now. */
const LATELY = 15 * MIN
/** With this many others heard, silence from one says something. */
const LISTENED = 5
/** A caller counts this long after it was last read. */
const CALLING = 2 * MIN
/** Spotters are counted by the logger over 10 minutes. This many may mean a crowd. */
const MANY_SPOTTERS = 3

export type Chance = "good" | "fair" | "poor" | "unknown"
export type Judged = {
  /** 0 to 100, for sorting. */
  rank: number
  chance: Chance
  /** Stations read calling it, or null when no decoder reads them. */
  callers: number | null
  /** People say it is busy, or many report it. */
  busy: boolean
  /** Why it is worth it, then why it may answer, then who else calls. */
  reasons: string[]
}
/** Where the operator is, by the country file. */
export type OwnPlace = { continent: string; cqZone: number } | null

const age = (s: SpotRow, source: string) => s.ages?.[source] ?? s.heardMs
/** Whether the own receiver heard it lately. */
export const heardHere = (s: SpotRow, now: number): boolean => s.sources.includes("suite") && now - age(s, "suite") <= LATELY

/** What is on the air for everyone, worked out once for all spots. */
type Scene = {
  now: number
  own: OwnPlace
  /** Calls the own receiver heard lately, by band and kind of mode. */
  heard: Map<string, Set<string>>
  /** The same by band and continent. */
  from: Set<string>
  /** Who calls a station, by its call and band. */
  callers: Map<string, Set<string>>
}
const on = (s: SpotRow) => `${s.band ?? ""} ${modeGroup(s.mode)}`

export function scene(spots: readonly SpotRow[], own: OwnPlace, ownCall: string, now: number): Scene {
  const all: Scene = { now, own, heard: new Map(), from: new Set(), callers: new Map() }
  const add = (map: Map<string, Set<string>>, key: string, call: string) => map.set(key, (map.get(key) ?? new Set()).add(call))
  for (const s of spots) {
    if (heardHere(s, now)) {
      add(all.heard, on(s), s.call)
      if (s.continent) all.from.add(`${s.band ?? ""} ${s.continent}`)
    }
    if (s.decode?.to && now - s.decode.utcMs <= CALLING && s.call !== ownCall) add(all.callers, `${s.decode.to} ${s.band ?? ""}`, s.call)
  }
  return all
}

/** What the log would gain, from 0 to 60, with the reasons. */
function worth(s: RosterRow): [number, string[]] {
  const calls = s.exchange === "calling you"
  let points = calls ? 60 : 0
  for (const need of s.needs) {
    const what = /entity|zone|continent/.test(need) ? 30 : /state|island|park|summit/.test(need) ? 20 : 12
    const sure = need.endsWith(", perhaps") ? 0.3 : everNew(need) ? 1 : need.startsWith("unconfirmed") ? 0.4 : 0.6
    // The second reason adds less than the first.
    points += (what * sure) / (points > 0 ? 2 : 1)
  }
  if (s.watched.length) points += 25
  return [Math.min(60, points), [...(calls ? ["it is calling you"] : []), ...s.needs, ...s.watched.map((w) => `watched: ${w}`)]]
}

/** How likely it hears this station. 50 when nothing says either way. */
function likely(s: RosterRow, all: Scene): [number, Chance, string[]] {
  const why: string[] = []
  let points = 50
  const say = (by: number, reason: string) => {
    points += by
    why.push(reason)
  }
  const band = s.band?.toUpperCase() ?? s.mhz
  if (s.exchange === "calling you") points += 50
  if (s.heardMe) say(35, "it heard you in the last hour")
  else if (s.reach) say(20, reachText(s))
  if (heardHere(s, all.now)) {
    say(25, "your receiver hears it")
    const db = s.decode?.snr
    if (db !== undefined && db >= -5) say(10, `strong, ${db} dB`)
    if (db !== undefined && db <= -18) say(-10, `weak, ${db} dB`)
  } else {
    if ((all.heard.get(on(s))?.size ?? 0) >= LISTENED) say(-25, `your receiver hears others on ${band}, but not this one`)
    else if (s.continent && all.from.has(`${s.band ?? ""} ${s.continent}`)) say(15, `your receiver hears ${s.continent} on ${band}`)
    if (all.own && s.reporterZone && s.reporterZone === all.own.cqZone) say(10, "heard in your CQ zone")
    else if (all.own && s.reporterContinent && s.reporterContinent !== all.own.continent) say(-10, `heard in ${s.reporterContinent}, not near you`)
  }
  const evidence = why.length > 0
  if (s.movedTo) say(-40, `it went to ${s.movedTo}`)
  if (s.trust === "doubtful") say(-30, s.maybe ? `the call may be ${s.maybe}` : "the call may be wrong")
  const minutes = Math.floor((all.now - s.heardMs) / MIN)
  if (minutes >= 10) say(-15, `last heard ${minutes} minutes ago`)
  points = Math.max(0, Math.min(100, points))
  const chance = points >= 75 ? "good" : points < 40 ? "poor" : evidence ? "fair" : "unknown"
  return [points, chance, why]
}

const SAYS_BUSY = /\b(pile ?-?up|pileup|big pile|split|qsx|up ?\d*(-\d+)?)\b/i

export function judge(s: RosterRow, all: Scene): Judged {
  const [value, gains] = worth(s)
  const [odds, chance, why] = likely(s, all)
  const reads = modeGroup(s.mode) === "Digital" && heardHere(s, all.now)
  const callers = reads ? all.callers.get(`${s.call} ${s.band ?? ""}`)?.size ?? 0 : null
  const people = s.people ?? 0
  const busy = SAYS_BUSY.test(s.comment) || people >= MANY_SPOTTERS
  const crowd = callers !== null ? Math.min(20, callers * 4) : busy ? 12 : 0
  const others = callers === null ? (busy ? ["may be busy"] : []) : [callers === 0 ? "nobody heard calling it" : `${callers} calling it`]
  // Something the log lacks weighs as much as the chance to work it.
  const rank = s.dupe || s.mine || isBeacon(s) ? 0 : Math.round(Math.max(0, value + odds * 0.4 * (value > 0 ? 1 : 0.5) - crowd))
  return { rank, chance, callers, busy, reasons: [...gains, ...why, ...others] }
}

/** Every spot with its judgement. `every` are all spots, also those a rule hides. */
export function judged(rows: readonly RosterRow[], every: readonly SpotRow[], own: OwnPlace, ownCall: string, now: number): RosterRow[] {
  const all = scene(every, own, ownCall, now)
  return rows.map((s) => ({ ...s, judged: judge(s, all) }))
}

/** What the own receiver hears before the rest. Each part keeps its order. */
export const heardFirst = <S extends SpotRow>(rows: readonly S[], now: number): S[] =>
  [...rows.filter((s) => heardHere(s, now)), ...rows.filter((s) => !heardHere(s, now))]

/** How long a station that was passed over is left out. */
export const PASS_MS = 10 * MIN
export const passKey = (s: Pick<SpotRow, "call" | "band">) => `${s.call} ${s.band ?? ""}`

/** The station to try next, or null: one the log needs, not already in work, with some chance. */
export function nextBest(rows: readonly RosterRow[], passed: ReadonlyMap<string, number>, now: number, skip = ""): RosterRow | null {
  const fits = rows.filter((s) => s.judged && s.judged.rank > 0 && s.judged.chance !== "poor" && (s.exchange === "calling you" || s.needs.length > 0 || s.watched.length > 0)
    && s.call !== skip && now - (passed.get(passKey(s)) ?? -Infinity) >= PASS_MS)
  return fits.reduce<RosterRow | null>((best, s) => (best === null || s.judged!.rank > best.judged!.rank || (s.judged!.rank === best.judged!.rank && s.heardMs > best.heardMs) ? s : best), null)
}

export const nextText = (s: RosterRow) => `${s.call}, ${s.mhz} ${s.mode}`.trim() + `: ${s.judged!.reasons.join("; ")}`
