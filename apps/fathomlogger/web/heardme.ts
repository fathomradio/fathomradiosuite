// Who heard the operator or the selected station, on the map: one mark for each station, or the
// reports counted in squares.

import type { MapViewProps } from "@fathom/map"
import { parseLocator } from "@fathom/map/geo"
import { boxOutline } from "@fathom/map/projection"
import type { MapObservation } from "@fathom/map/stations"
import type { HeardWhere } from "./api.ts"

type PaintedRegion = NonNullable<MapViewProps["regions"]>[number]

export const HORIZONS = { 15: "15 minutes", 60: "Hour", 360: "6 hours", 1440: "24 hours" } as const
export type HeardChoice = { show: "" | "stations" | "heat"; minutes: number; band: string; /** Of the selected spot, not of the operator. */ other: boolean; /** The heat map takes the place of the grid cells. */ alone: boolean }

const KEY = "fathomlogger.heardme"
type Store = Pick<Storage, "getItem" | "setItem">
/** Off until the operator turns it on. */
export function readHeard(store: Store = localStorage): HeardChoice {
  try {
    const v = JSON.parse(store.getItem(KEY) ?? "null") as Partial<HeardChoice> | null
    return {
      show: v?.show === "stations" || v?.show === "heat" ? v.show : "",
      minutes: v?.minutes !== undefined && v.minutes in HORIZONS ? v.minutes : 60,
      band: typeof v?.band === "string" ? v.band.slice(0, 8) : "",
      other: v?.other === true,
      alone: v?.alone === true,
    }
  } catch {
    return { show: "", minutes: 60, band: "", other: false, alone: false }
  }
}
export const saveHeard = (choice: HeardChoice, store: Store = localStorage) => store.setItem(KEY, JSON.stringify(choice))

/** Said of a grid that a station gave the network it reports to. */
export const FROM_NETWORK = "grid it gives PSK Reporter"

/** The newest report of each station on each band. */
export function heardMarks(all: HeardWhere[]): MapObservation[] {
  const seen = new Set<string>()
  return all.flatMap((h) => {
    const key = `${h.reporter} ${h.band}`
    if (seen.has(key)) return []
    seen.add(key)
    return [{
      sourceId: key, layer: "heardme", label: h.reporter, observedAt: h.atMs, locator: h.grid, frequencyHz: h.freqHz, mode: h.mode, band: h.band,
      source: ["PSK Reporter", h.db === null ? "" : `${h.db} dB`, h.band, h.mode, FROM_NETWORK].filter(Boolean).join(", "),
    }]
  })
}

/** Squares of 10 by 5 degrees, about as large as a small country. */
const [WIDE, HIGH] = [10, 5]
export function heardHeat(all: HeardWhere[], whom = "you"): PaintedRegion[] {
  const squares = new Map<string, { west: number; south: number; reports: number; stations: Set<string> }>()
  for (const h of all) {
    const at = parseLocator(h.grid)?.center
    if (!at) continue
    const [west, south] = [Math.floor(at.lon / WIDE) * WIDE, Math.floor(at.lat / HIGH) * HIGH]
    const key = `${west} ${south}`
    const square = squares.get(key) ?? { west, south, reports: 0, stations: new Set<string>() }
    square.reports++
    square.stations.add(h.reporter)
    squares.set(key, square)
  }
  const most = Math.max(1, ...[...squares.values()].map((s) => s.reports))
  return [...squares].map(([key, s]) => ({
    region: { code: `heard-${key}`, name: `Heard ${whom}`, rings: [boxOutline({ south: s.south, north: s.south + HIGH, west: s.west, east: s.west + WIDE })] },
    title: `Heard ${whom} here: ${reportsText(s.reports, s.stations.size)}`, color: "#d6409f",
    // By the logarithm, so that one busy place does not hide the others.
    opacity: 0.2 + 0.5 * (most > 1 ? Math.log(s.reports) / Math.log(most) : 1),
  }))
}

const count = (n: number, of: string) => `${n} ${of}${n === 1 ? "" : "s"}`
export const reportsText = (reports: number, stations: number) => `${count(reports, "report")} from ${count(stations, "station")}`

/** The line under the map. */
export function heardText(all: HeardWhere[], choice: HeardChoice, whom = "you"): string {
  const when = choice.minutes === 60 ? "in the last hour" : `in the last ${HORIZONS[choice.minutes as keyof typeof HORIZONS].toLowerCase()}`
  const where = choice.band ? ` on ${choice.band}` : ""
  if (!all.length) return `Nobody is known to have heard ${whom}${where} ${when}. Ask PSK Reporter under Activity`
  return `Heard ${whom}${where} ${when}: ${reportsText(all.length, new Set(all.map((h) => h.reporter)).size)}`
}
