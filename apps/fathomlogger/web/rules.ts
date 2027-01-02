// What the operator hunts, watches for and ignores in the spot list.
// The logbook works out what a hunt still needs. Watching and ignoring
// happen here and change nothing in the log.

import { BANDS } from "./bandmap.ts"
import { daysSince } from "./lists.ts"
import type { Judged } from "./rank.ts"
import { modeGroup, TRUST, type SpotRow } from "./bus.ts"

export const HUNT_SCOPES = [
  ["log", "The whole log"],
  ["band", "Each band"],
  ["mode", "CW, phone and digital apart"],
  ["bandMode", "Each band and mode group"],
  ["oneMode", "Each mode by itself"],
  ["bandOneMode", "Each band and each mode"],
] as const

export const HUNT_KINDS = [
  ["dxcc", "Entities"],
  ["was", "US states"],
  ["county", "US counties"],
  ["vucc", "Grids"],
  ["waz", "CQ zones"],
  ["iota", "Islands"],
  ["pota", "Parks"],
  ["sota", "Summits"],
  ["wwff", "WWFF areas"],
  ["itu", "ITU zones"],
  ["continent", "Continents"],
  ["prefix", "Prefixes"],
  ["marathoncountry", "Marathon countries"],
  ["marathonzone", "Marathon zones"],
  ["goals", "Award goals"],
] as const

export type HuntScope = (typeof HUNT_SCOPES)[number][0]
export type HuntKind = (typeof HUNT_KINDS)[number][0]
/** Hunted until the operator chooses. */
const USUAL: HuntKind[] = ["dxcc", "was", "vucc", "waz", "iota", "pota", "sota", "wwff", "goals"]
export type Hunt = { scope: HuntScope; confirmed: boolean; kinds: HuntKind[] }

export const WATCH_FIELDS = [
  ["call", "Call"],
  ["reference", "Park or summit"],
  ["grid", "Grid"],
  ["entity", "Entity"],
  ["spotter", "Spotter"],
  ["comment", "Comment or message"],
  ["to", "Station called"],
] as const
export const WATCH_HOW = [
  ["is", "is"],
  ["has", "contains"],
  ["pattern", "matches pattern"],
] as const

export type Watch = {
  name: string
  field: (typeof WATCH_FIELDS)[number][0]
  how: (typeof WATCH_HOW)[number][0]
  text: string
  /** The last UTC day it applies, `2026-12-31`, or empty for no end. */
  until: string
  on: boolean
}

export const IGNORE_FIELDS = [
  ["call", "Call"],
  ["entity", "Entity"],
  ["zone", "CQ zone"],
  ["grid", "Grid"],
  ["cq", "CQ directed to"],
  ["cqFrom", "Directed CQs from entity"],
  ["spotter", "Spotter"],
  ["spotterContinent", "Spotter's continent"],
  ["spotterZone", "Spotter's CQ zone"],
] as const
export type Ignore = { field: (typeof IGNORE_FIELDS)[number][0]; text: string }

export const SPOT_MINUTES = [1, 5, 10, 15, 30, 45, 60] as const

export const LOTW_DAYS = [0, 30, 90, 180, 365] as const

/** What a station must have to be shown. All of the chosen ones together. */
export const ONLY = [
  ["cq", "Calling CQ"],
  ["call", "Not in the log"],
  ["grid", "Grid known"],
  ["heardme", "Heard me"],
  ["lotw", "Uses LoTW"],
  ["eqsl", "Uses eQSL"],
  ["oqrs", "Takes card requests"],
] as const
export type Only = (typeof ONLY)[number][0]

/** Which stations to keep to, by the operator's own entity. */
export const FROM = [
  ["", "anywhere"],
  ["other", "other entities"],
  ["same", "my entity"],
] as const
export type From = (typeof FROM)[number][0]

/** Where spots come from. */
export const FEEDS = [
  ["", "Every feed"],
  ["cluster", "Cluster"],
  ["rbn", "RBN"],
  ["suite", "Other Fathom apps"],
  ["pota", "Park site"],
  ["wwff", "WWFF site"],
] as const
export type Feed = (typeof FEEDS)[number][0]
export const RULE_MODES = ["CW", "Phone", "Digital"] as const
type RuleMode = (typeof RULE_MODES)[number]

/** The spots a set of rules is for. An empty one is any. */
export type Scope = { band: string; feed: Feed; modes: RuleMode[] }
export type OwnRules = Scope & { rules: RuleSet }

/** The usual rules, and the ones some spots have instead. */
/** How well a spot is supported. */
export const BACKED = [
  ["", "any"],
  ["single", "no likely wrong calls"],
  ["likely", "two or more"],
  ["sure", "three or more"],
] as const
export type Backed = (typeof BACKED)[number][0]

/** Whether it has the support asked for. A spot from an app that does not say has it. */
export const backed = (least: Backed, s: Pick<SpotRow, "trust">): boolean => !least || !s.trust || TRUST.indexOf(s.trust) >= TRUST.indexOf(least)

export type Rules = RuleSet & { own: OwnRules[] }

export type RuleSet = {
  hunt: Hunt
  only: Only[]
  /** With `lotw`: the last upload is no older than this many days. 0 is any. */
  lotwDays: number
  /** Take a closing message, such as RR73, for a CQ. */
  closing: boolean
  from: From
  watch: Watch[]
  ignore: Ignore[]
  /** Leave out spots of the operator's own call. */
  hideOwn: boolean
  hideBeacons: boolean
  hideContest: boolean
  /** The least support a spot needs to be shown. */
  trust: Backed
  /** How long a spot stays after it was last heard. */
  minutes: number
  /** For decoded stations only, as other spots have no such readings. Null is no limit. */
  minDb: number | null
  /** The largest time error in seconds, or 0 for any. */
  maxDt: number
  /** The audio range in hertz. */
  audio: [number, number] | null
}
export const MAX_DT = [0, 0.5, 1, 1.5, 2] as const

export const NO_RULES: Rules = {
  hunt: { scope: "log", confirmed: false, kinds: USUAL },
  only: [],
  lotwDays: 0,
  closing: false,
  from: "",
  watch: [],
  ignore: [],
  hideOwn: false,
  hideBeacons: false,
  hideContest: false,
  trust: "",
  minutes: 30,
  minDb: null,
  maxDt: 0,
  audio: null,
  own: [],
}

const RULES_KEY = "fathomlogger.spots.rules"
const has = <T extends string>(list: readonly (readonly [T, string])[], value: unknown): value is T => list.some(([v]) => v === value)
const day = (text: unknown) => typeof text === "string" && /^(\d{4}-\d\d-\d\d)?$/.test(text)

/** Saved rules. One that cannot be read is left out, and the rest stay. */
export function readRules(store: Pick<Storage, "getItem">): Rules {
  try {
    const saved = JSON.parse(store.getItem(RULES_KEY) ?? "{}") as Partial<Rules> | null
    const own = (Array.isArray(saved?.own) ? saved.own : []).flatMap((o: Partial<OwnRules> | null): OwnRules[] => {
      const scope = {
        band: typeof o?.band === "string" && o.band in BANDS ? o.band : "",
        feed: has(FEEDS, o?.feed) ? o.feed : "" as const,
        modes: RULE_MODES.filter((m) => Array.isArray(o?.modes) && o.modes.includes(m)),
      }
      return o?.rules && isScope(scope) ? [{ ...scope, rules: readSet(o.rules) }] : []
    })
    return { ...readSet(saved), own: own.filter((o, at) => own.findIndex((other) => scopeName(other) === scopeName(o)) === at) }
  } catch {
    return NO_RULES
  }
}

function readSet(saved: Partial<RuleSet> | null): RuleSet {
  const list = <T>(items: unknown) => (Array.isArray(items) ? (items.filter((i) => i && typeof i === "object" && typeof i.text === "string") as T[]) : [])
  const hunt = saved?.hunt
  return {
    hunt: {
      scope: has(HUNT_SCOPES, hunt?.scope) ? hunt.scope : "log",
      confirmed: hunt?.confirmed === true,
      kinds: Array.isArray(hunt?.kinds) ? hunt.kinds.filter((k) => has(HUNT_KINDS, k)) : NO_RULES.hunt.kinds,
    },
    only: Array.isArray(saved?.only) ? saved.only.filter((o) => has(ONLY, o)) : [],
    lotwDays: LOTW_DAYS.find((d) => d === saved?.lotwDays) ?? 0,
    closing: saved?.closing === true,
    from: has(FROM, saved?.from) ? saved.from : "",
    watch: list<Watch>(saved?.watch)
      .map((w) => ({ ...w, name: String(w.name ?? ""), until: w.until ?? "", on: w.on !== false }))
      .filter((w) => has(WATCH_FIELDS, w.field) && has(WATCH_HOW, w.how) && day(w.until) && !watchProblem(w)),
    ignore: list<Ignore>(saved?.ignore).filter((i) => has(IGNORE_FIELDS, i.field) && i.text.trim()),
    hideOwn: saved?.hideOwn === true,
    hideBeacons: saved?.hideBeacons === true,
    hideContest: saved?.hideContest === true,
    trust: has(BACKED, saved?.trust) ? saved.trust : "",
    minutes: SPOT_MINUTES.find((m) => m === saved?.minutes) ?? NO_RULES.minutes,
    minDb: typeof saved?.minDb === "number" && saved.minDb >= -40 && saved.minDb <= 40 ? Math.round(saved.minDb) : null,
    maxDt: MAX_DT.find((m) => m === saved?.maxDt) ?? 0,
    audio: audioRange(saved?.audio),
  }
}

/** Two frequencies in order, within what a receiver passes, or null. */
export function audioRange(value: unknown): [number, number] | null {
  if (!Array.isArray(value) || value.length !== 2 || !value.every((v) => typeof v === "number" && v >= 0 && v <= 6_000)) return null
  return value[0] < value[1] ? [value[0], value[1]] : null
}

/** Whether a decode is within the limits. Anything not from a decoder is. */
export const inLimits = ({ minDb, maxDt, audio }: Pick<RuleSet, "minDb" | "maxDt" | "audio">, s: Pick<SpotRow, "decode">): boolean =>
  !s.decode
  || (minDb === null || s.decode.snr >= minDb)
  && (maxDt === 0 || Math.abs(s.decode.dtMs) <= maxDt * 1000)
  && (audio === null || s.decode.audioHz === null || (s.decode.audioHz >= audio[0] && s.decode.audioHz <= audio[1]))

/** Whether it names some spots, and not all of them. */
export const isScope = (s: Scope) => s.band !== "" || s.feed !== "" || s.modes.length > 0

export const scopeName = (s: Scope) =>
  [s.band, s.modes.join(" and "), s.feed && FEEDS.find(([f]) => f === s.feed)![1]].filter(Boolean).join(", ")

/** Which set of `rules.own` a spot follows, or -1 for the usual rules. The first that covers it. */
export const ownFor = (rules: Rules, s: Pick<SpotRow, "band" | "mode" | "sources">): number =>
  rules.own.findIndex((o) => (!o.band || o.band === s.band) && (!o.feed || s.sources.includes(o.feed)) && (o.modes.length === 0 || o.modes.some((m) => m === modeGroup(s.mode))))

/**
 * The spot with the sources that still count, or null. Each one stays for the
 * minutes that the rules give its feed, from its own last report.
 */
export function living(all: Rules, s: SpotRow, now: number): SpotRow | null {
  const sources = s.sources.filter((source) => {
    const { minutes } = all.own[ownFor(all, { ...s, sources: [source] })]?.rules ?? all
    return (s.ages?.[source] ?? s.heardMs) >= now - minutes * 60_000
  })
  return sources.length === 0 ? null : sources.length === s.sources.length ? s : { ...s, sources }
}

export type OwnHunt = { band: string | null; feed: string | null; modes: string[]; hunt: Hunt }

/** The hunts of `rules.own`, as the logbook takes them. */
export const ownHunts = (rules: Rules): OwnHunt[] => rules.own.map((o) => ({
  band: o.band || null, feed: o.feed || null, modes: o.modes.map((m) => m.toLowerCase()), hunt: logHunt(o.rules.hunt),
}))

/** A hunt as the logbook takes it. The page works out award goals by itself. */
export const logHunt = (hunt: Hunt): Hunt => ({ ...hunt, kinds: hunt.kinds.filter((k) => k !== "goals") })

export function saveRules(store: Pick<Storage, "setItem">, rules: Rules): void {
  store.setItem(RULES_KEY, JSON.stringify(rules))
}

/** Why a watch cannot be used, or null. */
export function watchProblem(w: Pick<Watch, "how" | "text">): string | null {
  if (!w.text.trim()) return "Enter what to watch for"
  if (w.text.length > 100) return "Use up to 100 characters"
  if (w.how !== "pattern") return null
  try {
    new RegExp(w.text, "i")
    return null
  } catch {
    return "That pattern is not a regular expression"
  }
}

/** The values of a spot a rule looks at. */
function values(field: Watch["field"] | Ignore["field"], s: SpotRow): string[] {
  switch (field) {
    case "call": return [s.call]
    case "spotter": return [s.reporter]
    case "spotterContinent": return s.reporterContinent ? [s.reporterContinent] : []
    case "spotterZone": return s.reporterZone ? [String(s.reporterZone)] : []
    case "comment": return [s.comment]
    case "cq": return directedTo(s.comment)
    case "cqFrom": return s.entity && directedTo(s.comment).length ? [s.entity] : []
    case "to": return s.decode?.to ? [s.decode.to] : []
    case "grid": return s.grid ? [s.grid] : []
    case "entity": return s.entity ? [s.entity] : []
    case "zone": return s.cqZone ? [String(s.cqZone)] : []
    case "reference": return s.activations.flatMap((a) => (a.reference ? [a.reference] : []))
  }
}

const same = (a: string, b: string) => a.trim().toUpperCase() === b.trim().toUpperCase()

/**
 * A skimmer signs its spots `K1ABC-#`, and nodes add numbers such as
 * `K1ABC-3`. A rule for the plain call covers them all.
 */
const plainSpotter = (call: string) => call.replace(/-(#|\d+)$/, "")

export function watchMatches(w: Watch, s: SpotRow, today: string): boolean {
  if (!w.on || (w.until && today > w.until)) return false
  const wanted = w.text.trim().toUpperCase()
  const test: (value: string) => boolean =
    w.how === "pattern" ? (v) => new RegExp(w.text, "i").test(v)
    : w.how === "has" ? (v) => v.toUpperCase().includes(wanted)
    : (v) => same(v, wanted) || (w.field === "spotter" && same(plainSpotter(v), wanted))
      // FN31 is a square, and a station inside it may give six characters.
      || (w.field === "grid" && v.toUpperCase().startsWith(wanted))
  return values(w.field, s).some(test)
}

export function ignoreMatches(i: Ignore, s: SpotRow): boolean {
  return values(i.field, s).some((v) =>
    same(v, i.text)
    || (i.field === "spotter" && same(plainSpotter(v), i.text))
    || (i.field === "grid" && v.toUpperCase().startsWith(i.text.trim().toUpperCase())))
}

/** A beacon, by its call or by what the spotter wrote. */
export const isBeacon = (s: Pick<SpotRow, "call" | "comment">) => /\/B$/i.test(s.call) || /\b(beacon|bcn|ncdxf)\b/i.test(s.comment)

/**
 * A general CQ, by the comment. A contest CQ, such as `CQ TEST`, is not one,
 * and `CQ zone 5` or `CQ 14` names a zone.
 */
export const callsCq = (comment: string) =>
  /\bCQ\b(?!\s*(zone\b|z?\d))/i.test(comment) && !isContest(comment)

/** A station in a contest, by the comment. */
export const isContest = (comment: string) => /\b(test|contest|WPX|WW)\b/i.test(comment)

/** A station that has just finished, and may be free to call. */
export const isClosing = (comment: string) => /\b(RR73|73|TU)\b/i.test(comment)

/** Words after CQ that say what the station does, not whom it calls. */
const NOT_WHOM = ["POTA", "SOTA", "WWFF", "IOTA", "TEST", "WPX", "WW", "QRP", "UP", "DE", "ON", "TNX", "ZONE"]

/** Whom a CQ is for: `DX` in `CQ DX`. Empty for a CQ to anyone. */
export function directedTo(comment: string): string[] {
  const to = /\bCQ\s+([A-Z]{2,4})\b/i.exec(comment)?.[1].toUpperCase()
  return to && !NOT_WHOM.includes(to) ? [to] : []
}

/** Whether a station has what the operator asks for. A new activation always does. */
const passes = ({ only, closing, from, lotwDays }: RuleSet, s: SpotRow, ownEntity: string, heardMe: boolean, now: number) =>
  s.activations.some((a) => a.status === "new")
  // Without a country file nothing says which entity is the operator's own.
  || (from === "" || !ownEntity || (s.entity ? same(s.entity, ownEntity) === (from === "same") : false))
  && only.every((o) => {
    switch (o) {
      case "cq": return callsCq(s.comment) || (closing && isClosing(s.comment))
      case "call": return !s.known
      case "grid": return Boolean(s.grid)
      case "heardme": return heardMe
      case "lotw": return Boolean(s.member?.lotw) && (lotwDays === 0 || daysSince(s.member!.lotw!, now) <= lotwDays)
      case "eqsl": return s.member?.eqsl === true
      case "oqrs": return s.member?.oqrs === true
    }
  })

/** The same station with or without `/P` and the like. */
const ownCall = (call: string, own: string) => own.trim() !== "" && call.toUpperCase().split("/").includes(own.trim().toUpperCase())

/** How a watch reads in the list. */
export function watchLabel(w: Watch): string {
  return w.name.trim() || w.text.trim()
}

/** `mine` is a spot of the operator's own call. `heardMe` is a station that reported hearing it. */
export type RosterRow = SpotRow & { watched: string[]; /** `park to park` while the operator is at one too. */ both?: string | null; mine?: boolean; heardMe?: boolean; /** Stations of its entity that reported hearing the operator on its band in the last hour. */ reach?: number; /** From `rank.ts`. */ judged?: Judged }

const heardKey = (call: string, band: string | null) => `${plainSpotter(call).toUpperCase()} ${(band ?? "").toUpperCase()}`

/**
 * Who heard `own`, by call and band: from the kept reports of the last hour,
 * and from the spots of `own` in the list, such as a skimmer's.
 */
export function heardBy(own: string, reports: [string, string][], spots: Pick<SpotRow, "call" | "band" | "reporter" | "heardMs">[], now: number): Set<string> {
  const from = spots.filter((s) => ownCall(s.call, own) && !same(plainSpotter(s.reporter), own) && s.heardMs >= now - 3_600_000)
  return new Set([...reports.map(([call, band]) => heardKey(call, band)), ...from.map((s) => heardKey(s.reporter, s.band))])
}

/**
 * The spots after the rules, each with the watches it matches, and how many
 * were hidden. A watch shows a station that an entity, zone, grid or spotter
 * rule would hide, but not one ignored by its own call. The station being
 * worked is always shown, and so is one calling the operator or one a decoder
 * is set to. An old spot of it goes like any other.
 */
export function applyRules(
  all: Rules, spots: SpotRow[], working: string, today: string, own = "", now = 0, ownEntity = "",
  /** The award goals a spot would bring closer. */
  goals: (s: SpotRow, confirmed: boolean) => string[] = () => [],
  /** From `heardBy`. */
  heardOwn: ReadonlySet<string> = new Set(),
): { rows: RosterRow[]; hidden: number } {
  const rows: RosterRow[] = []
  let recent = 0
  for (const spot of spots) {
    const s = living(all, spot, now)
    if (!s) continue
    const rules = all.own[ownFor(all, s)]?.rules ?? all
    recent += 1
    const watched = rules.watch.filter((w) => watchMatches(w, s, today)).map(watchLabel)
    const matching = rules.ignore.filter((i) => ignoreMatches(i, s))
    const mine = ownCall(s.call, own)
    const heardMe = heardOwn.has(heardKey(s.call, s.band))
    const hide = matching.some((i) => i.field === "call") || (rules.hideOwn && mine)
      || ((matching.length > 0 || (rules.hideBeacons && isBeacon(s)) || (rules.hideContest && isContest(s.comment)) || !backed(rules.trust, s) || !inLimits(rules, s) || !passes(rules, s, ownEntity, heardMe, now)) && watched.length === 0)
    if (!hide || same(s.call, working) || s.exchange) rows.push({ ...s, needs: [...s.needs, ...(rules.hunt.kinds.includes("goals") ? goals(s, rules.hunt.confirmed) : []).map((g) => `for ${g}`)], watched, ...(mine && { mine }), ...(heardMe && { heardMe }) })
  }
  return { rows, hidden: recent - rows.length }
}

/** The ignore rules one click away for a spot. */
export function ignoreChoices(s: SpotRow): Ignore[] {
  const one = (field: Ignore["field"], text: string | null | undefined): Ignore[] => (text ? [{ field, text }] : [])
  return [
    ...one("call", s.call),
    ...one("entity", s.entity),
    ...one("zone", s.cqZone ? String(s.cqZone) : null),
    ...one("grid", s.grid?.slice(0, 4)),
    ...one("cq", directedTo(s.comment)[0]),
    ...one("cqFrom", directedTo(s.comment).length ? s.entity : null),
    ...one("spotter", plainSpotter(s.reporter)),
    ...one("spotterContinent", s.reporterContinent),
    ...one("spotterZone", s.reporterZone ? String(s.reporterZone) : null),
  ]
}

export const NEW_WATCH: Watch = { name: "", field: "call", how: "is", text: "", until: "", on: true }

/** `rules` with a watch for exactly this, once. */
export function addWatch<R extends RuleSet>(rules: R, field: Watch["field"], text: string): R {
  if (rules.watch.some((w) => w.on && !w.until && w.field === field && w.how === "is" && same(w.text, text))) return rules
  return { ...rules, watch: [...rules.watch, { ...NEW_WATCH, field, text: text.trim() }] }
}

/** `rules` with `next` ignored once. */
export function addIgnore<R extends RuleSet>(rules: R, next: Ignore): R {
  if (rules.ignore.some((i) => i.field === next.field && same(i.text, next.text))) return rules
  return { ...rules, ignore: [...rules.ignore, { ...next, text: next.text.trim() }] }
}
