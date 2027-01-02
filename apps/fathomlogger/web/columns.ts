// The columns of the spot list: which, in what order, how they look and what
// they sort by. The call always comes first and stays in view.

import { parseLocator, path, type LatLon } from "@fathom/map/geo"

import { turnOf } from "./decodes.ts"
import { placeGrid } from "./activations.ts"
import { TRUST, type SpotRow } from "./bus.ts"
import { callsCq, type Feed, type RosterRow } from "./rules.ts"

export const COLUMNS = [
  ["mhz", "MHz"],
  ["band", "Band"],
  ["mode", "Mode"],
  ["needed", "Needed"],
  ["refs", "Park or summit"],
  ["entity", "Entity"],
  ["continent", "Continent"],
  ["zone", "CQ zone"],
  ["itu", "ITU zone"],
  ["prefix", "Prefix"],
  ["state", "State"],
  ["county", "County"],
  ["grid", "Grid"],
  ["services", "Confirms by"],
  ["km", "Distance"],
  ["bearing", "Bearing"],
  ["spotter", "Heard by"],
  ["heard", "UTC"],
  ["comment", "Comment"],
  ["db", "dB"],
  ["dt", "DT"],
  ["audio", "Audio Hz"],
  ["to", "Calling"],
  ["turn", "Turn"],
  ["age", "Age"],
  ["gave", "Gave you"],
  ["program", "Decoder"],
  ["trust", "Reports"],
  ["rank", "Rank"],
  ["chance", "Chance"],
  ["callers", "Callers"],
] as const
export type Column = (typeof COLUMNS)[number][0]
export type SortBy = Column | "call"

/** Colors of the window's own theme, so each one can be read in light and dark. */
export const INKS = [
  ["", "Usual"],
  ["muted", "Muted"],
  ["accent", "Accent"],
  ["bold", "Bold"],
] as const
export type Ink = (typeof INKS)[number][0]

export type Layout = {
  /** Every column once, in order. */
  order: Column[]
  shown: Column[]
  inks: Partial<Record<Column, Ink>>
  /** What to sort by, or null for the newest first. */
  sort: { by: SortBy; down: boolean } | null
}

const ALL = COLUMNS.map(([c]) => c)
export const USUAL: Layout = {
  order: ALL,
  shown: ["mhz", "mode", "needed", "refs", "spotter", "comment"],
  inks: {},
  sort: null,
}

const KEY = "fathomlogger.spots.columns"
/** One feed shown by itself can have its own columns. */
const keyFor = (feed: Feed) => (feed ? `${KEY}.${feed}` : KEY)
const isColumn = (value: unknown): value is Column => ALL.includes(value as Column)

/** The saved layout, for one feed or for all. A feed without one takes the one for all. A column that a later version added goes to the end, hidden. */
export function readLayout(store: Pick<Storage, "getItem">, feed: Feed = ""): Layout {
  try {
    const saved = JSON.parse(store.getItem(keyFor(feed)) ?? store.getItem(KEY) ?? "null") as Partial<Layout> | null
    if (!saved || !Array.isArray(saved.order) || !Array.isArray(saved.shown)) return USUAL
    const order = [...new Set([...saved.order.filter(isColumn), ...ALL])]
    const inks = Object.entries(saved.inks ?? {}).filter(([c, ink]) => isColumn(c) && INKS.some(([i]) => i === ink))
    const by = saved.sort?.by
    return {
      order,
      shown: order.filter((c) => saved.shown!.includes(c)),
      inks: Object.fromEntries(inks),
      sort: by === "call" || isColumn(by) ? { by, down: saved.sort?.down === true } : null,
    }
  } catch {
    return USUAL
  }
}

export function saveLayout(store: Pick<Storage, "setItem">, layout: Layout, feed: Feed = ""): void {
  store.setItem(keyFor(feed), JSON.stringify(layout))
}

/** `layout` with a column one place earlier or later. */
export function moved(layout: Layout, column: Column, step: -1 | 1): Layout {
  const at = layout.order.indexOf(column)
  const to = at + step
  if (to < 0 || to >= layout.order.length) return layout
  const order = [...layout.order]
  ;[order[at], order[to]] = [order[to], order[at]]
  return { ...layout, order, shown: order.filter((c) => layout.shown.includes(c)) }
}

/** A click on a heading: up, down, then the newest first again. */
export function sorted(layout: Layout, by: SortBy): Layout {
  const now = layout.sort
  if (now?.by !== by) return { ...layout, sort: { by, down: false } }
  return { ...layout, sort: now.down ? null : { by, down: true } }
}

/**
 * The columns to draw. Band and mode come into view by themselves when the
 * spots shown differ in them, because a call alone would not say which is meant.
 */
export function columnsFor(layout: Layout, spots: readonly SpotRow[]): Column[] {
  const differ = (of: (s: SpotRow) => string | null) => new Set(spots.map(of)).size > 1
  const needed = (c: Column) =>
    (c === "band" && !layout.shown.includes("mhz") && differ((s) => s.band)) || (c === "mode" && differ((s) => s.mode))
  return layout.order.filter((c) => layout.shown.includes(c) || needed(c))
}

/** Range and bearing from the operator's grid, by the grid the spot gave, or else its listed park or summit. */
export function reach(s: SpotRow, home: LatLon | null): { km: number; bearing: number | null } | null {
  const grid = s.grid ?? placeGrid(s)
  const there = grid ? parseLocator(grid)?.center : undefined
  if (!home || !there) return null
  const way = path(home, there)
  return { km: Math.round(way.distanceKm), bearing: way.bearing === undefined ? null : Math.round(way.bearing) % 360 }
}

/** `LoTW eQSL OQRS`, by the public lists. */
export const services = (s: Pick<SpotRow, "member">): string =>
  [s.member?.lotw && "LoTW", s.member?.eqsl && "eQSL", s.member?.oqrs && "OQRS"].filter(Boolean).join(" ")

/** The US state the spot gave, or else the one of the station's home address. */
export const stateOf = (s: Pick<SpotRow, "state" | "homeState">): { state: string; home: boolean } | null =>
  s.state ? { state: s.state, home: false } : s.homeState ? { state: s.homeState, home: true } : null

/** `Hampden`, or every county the home address could be in. */
export const countiesOf = (s: Pick<SpotRow, "counties">): string[] => (s.counties ?? []).map((c) => c.slice(c.indexOf(",") + 1))

/** What a column says about a spot, as a number or text to compare. Null has nothing to say. */
function weight(s: RosterRow, by: SortBy, home: LatLon | null): number | string | null {
  switch (by) {
    case "call": return s.call
    case "mhz": case "band": return s.freqHz
    case "mode": return `${s.mode}${callsCq(s.comment) ? " CQ" : ""}` || null
    case "needed": return -(s.watched.length + s.needs.length) || null
    case "refs": return s.activations[0]?.reference ?? s.activations[0]?.program ?? null
    case "entity": return s.entity ?? null
    case "continent": return s.continent ?? null
    case "zone": return s.cqZone ?? null
    case "itu": return s.ituZone ?? null
    case "prefix": return s.prefix ?? null
    case "state": return stateOf(s)?.state ?? null
    case "county": return countiesOf(s).join(" or ") || null
    case "grid": return s.grid ?? placeGrid(s)
    case "services": return services(s) || null
    case "km": return reach(s, home)?.km ?? null
    case "bearing": return reach(s, home)?.bearing ?? null
    case "spotter": return s.reporter
    case "heard": return s.heardMs
    case "comment": return s.comment || null
    case "db": return s.decode?.snr ?? null
    case "dt": return s.decode?.dtMs ?? null
    case "audio": return s.decode?.audioHz ?? null
    case "to": return s.decode?.to || null
    case "turn": return s.decode ? turnOf(s.decode, s.periodS) : null
    // The youngest first, as the heading says age.
    case "age": return -s.heardMs
    case "gave": return s.gave ? Number(s.gave.db) : null
    case "program": return s.decode?.program ?? null
    // The surest first, and of those the one with the most reporters.
    // The best first.
    case "rank": return s.judged?.rank ? -s.judged.rank : null
    case "chance": return s.judged ? ["good", "fair", "unknown", "poor"].indexOf(s.judged.chance) : null
    case "callers": return s.judged?.callers ?? null
    case "trust": return s.trust ? -(TRUST.indexOf(s.trust) * 100 + (s.reporters ?? 0)) : null
  }
}

/** The spots in the order chosen. One with nothing in that column goes last either way. */
export function inOrder<S extends RosterRow>(spots: S[], sort: Layout["sort"], home: LatLon | null): S[] {
  if (!sort) return spots
  const rows = spots.map((s) => ({ s, w: weight(s, sort.by, home) }))
  const sign = sort.down ? -1 : 1
  rows.sort((a, b) => {
    if (a.w === null || b.w === null) return Number(a.w === null) - Number(b.w === null)
    return sign * (typeof a.w === "number" && typeof b.w === "number" ? a.w - b.w : String(a.w).localeCompare(String(b.w)))
  })
  return rows.map(({ s }) => s)
}
