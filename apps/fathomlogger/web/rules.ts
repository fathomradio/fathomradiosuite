// What the operator hunts, watches for and ignores in the spot list.
// The logbook works out what a hunt still needs. Watching and ignoring
// happen here and change nothing in the log.

import type { SpotRow } from "./bus.ts"

export const HUNT_SCOPES = [
  ["log", "The whole log"],
  ["band", "Each band"],
  ["mode", "CW, phone and digital apart"],
  ["bandMode", "Each band and mode group"],
] as const

export const HUNT_KINDS = [
  ["dxcc", "Entities"],
  ["was", "US states"],
  ["vucc", "Grids"],
  ["waz", "CQ zones"],
  ["iota", "Islands"],
  ["pota", "Parks"],
  ["sota", "Summits"],
] as const

export type HuntScope = (typeof HUNT_SCOPES)[number][0]
export type HuntKind = (typeof HUNT_KINDS)[number][0]
export type Hunt = { scope: HuntScope; confirmed: boolean; kinds: HuntKind[] }

export const WATCH_FIELDS = [
  ["call", "Call"],
  ["reference", "Park or summit"],
  ["grid", "Grid"],
  ["entity", "Entity"],
  ["spotter", "Spotter"],
  ["comment", "Comment"],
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
  ["spotter", "Spotter"],
] as const
export type Ignore = { field: (typeof IGNORE_FIELDS)[number][0]; text: string }

export type Rules = { hunt: Hunt; watch: Watch[]; ignore: Ignore[] }

export const NO_RULES: Rules = {
  hunt: { scope: "log", confirmed: false, kinds: HUNT_KINDS.map(([k]) => k) },
  watch: [],
  ignore: [],
}

const RULES_KEY = "fathomlogger.spots.rules"
const has = <T extends string>(list: readonly (readonly [T, string])[], value: unknown): value is T => list.some(([v]) => v === value)
const day = (text: unknown) => typeof text === "string" && /^(\d{4}-\d\d-\d\d)?$/.test(text)

/** Saved rules. One that cannot be read is left out, and the rest stay. */
export function readRules(store: Pick<Storage, "getItem">): Rules {
  try {
    const saved = JSON.parse(store.getItem(RULES_KEY) ?? "{}") as Partial<Rules> | null
    const list = <T>(items: unknown) => (Array.isArray(items) ? (items.filter((i) => i && typeof i === "object" && typeof i.text === "string") as T[]) : [])
    const hunt = saved?.hunt
    return {
      hunt: {
        scope: has(HUNT_SCOPES, hunt?.scope) ? hunt.scope : "log",
        confirmed: hunt?.confirmed === true,
        kinds: Array.isArray(hunt?.kinds) ? hunt.kinds.filter((k) => has(HUNT_KINDS, k)) : NO_RULES.hunt.kinds,
      },
      watch: list<Watch>(saved?.watch)
        .map((w) => ({ ...w, name: String(w.name ?? ""), until: w.until ?? "", on: w.on !== false }))
        .filter((w) => has(WATCH_FIELDS, w.field) && has(WATCH_HOW, w.how) && day(w.until) && !watchProblem(w)),
      ignore: list<Ignore>(saved?.ignore).filter((i) => has(IGNORE_FIELDS, i.field) && i.text.trim()),
    }
  } catch {
    return NO_RULES
  }
}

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
    case "comment": return [s.comment]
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

/** How a watch reads in the list. */
export function watchLabel(w: Watch): string {
  return w.name.trim() || w.text.trim()
}

export type RosterRow = SpotRow & { watched: string[] }

/**
 * The spots after the rules, each with the watches it matches, and how many
 * were hidden. A watch shows a station that an entity, zone, grid or spotter
 * rule would hide, but not one ignored by its own call. The station being
 * worked is always shown.
 */
export function applyRules(rules: Rules, spots: SpotRow[], working: string, today: string): { rows: RosterRow[]; hidden: number } {
  const rows: RosterRow[] = []
  for (const s of spots) {
    const watched = rules.watch.filter((w) => watchMatches(w, s, today)).map(watchLabel)
    const matching = rules.ignore.filter((i) => ignoreMatches(i, s))
    const hide = matching.some((i) => i.field === "call") || (matching.length > 0 && watched.length === 0)
    if (!hide || same(s.call, working)) rows.push({ ...s, watched })
  }
  return { rows, hidden: spots.length - rows.length }
}

/** The ignore rules one click away for a spot. */
export function ignoreChoices(s: SpotRow): Ignore[] {
  const one = (field: Ignore["field"], text: string | null | undefined): Ignore[] => (text ? [{ field, text }] : [])
  return [
    ...one("call", s.call),
    ...one("entity", s.entity),
    ...one("zone", s.cqZone ? String(s.cqZone) : null),
    ...one("grid", s.grid?.slice(0, 4)),
    ...one("spotter", plainSpotter(s.reporter)),
  ]
}

/** `rules` with `next` ignored once. */
export function addIgnore(rules: Rules, next: Ignore): Rules {
  if (rules.ignore.some((i) => i.field === next.field && same(i.text, next.text))) return rules
  return { ...rules, ignore: [...rules.ignore, { ...next, text: next.text.trim() }] }
}
