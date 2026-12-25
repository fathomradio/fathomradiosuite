// The entities behind the spots, and what the totals above the log say.

import type { Row } from "./api.ts"
import type { SpotRow } from "./bus.ts"
import { parseLocator, path, type LatLon } from "@fathom/map/geo"
import { distanceText, type Units } from "@fathom/ui/units"

/** The whole log in five numbers. */
export type LogTotals = { contacts: number; today: number; confirmed: number; entities: number; last: Row | null; lastEntity: string | null }

export type HeardEntity = { entity: string; calls: string[]; bands: string[]; needed: boolean }

/** Every entity of `spots` with its stations, the most stations first. A spot without an entity is in none. */
export function heardEntities(spots: readonly Pick<SpotRow, "call" | "entity" | "band" | "needs">[]): HeardEntity[] {
  const all = new Map<string, { calls: Set<string>; bands: Set<string>; needed: boolean }>()
  for (const s of spots) {
    if (!s.entity) continue
    const one = all.get(s.entity) ?? { calls: new Set(), bands: new Set(), needed: false }
    one.calls.add(s.call)
    if (s.band) one.bands.add(s.band)
    one.needed ||= s.needs.length > 0
    all.set(s.entity, one)
  }
  return [...all]
    .map(([entity, o]) => ({ entity, calls: [...o.calls].sort(), bands: [...o.bands], needed: o.needed }))
    .sort((a, b) => b.calls.length - a.calls.length || a.entity.localeCompare(b.entity))
}

export const heardCalls = (spots: readonly Pick<SpotRow, "call">[]): number => new Set(spots.map((s) => s.call)).size

/** `1 contact`, `1,204 contacts` */
export const counted = (n: number, one: string, many = `${one}s`) => `${n.toLocaleString("en-US")} ${n === 1 ? one : many}`

/** `N0CALL 19:44 · 20M CW · 599/579 · Aland Islands · 6,400 km · 38°`. The way is from `home` to the grid that was logged. */
export function lastText(log: Pick<LogTotals, "last" | "lastEntity">, home: LatLon | null, today: string, units: Units): string {
  const r = log.last
  if (!r) return ""
  const there = r.grid ? parseLocator(r.grid)?.center : undefined
  const way = home && there ? path(home, there) : null
  const time = `${r.time.slice(0, 2)}:${r.time.replace(":", "").slice(2, 4)}`
  return [
    `${r.call} ${r.date === today ? time : r.date}`,
    `${r.band} ${r.mode}`.trim(),
    (r.rstSent || r.rstRcvd) && `${r.rstSent || "–"}/${r.rstRcvd || "–"}`,
    log.lastEntity,
    way && distanceText(Math.round(way.distanceKm), units),
    way?.bearing !== undefined && `${Math.round(way.bearing) % 360}°`,
  ].filter(Boolean).join(" · ")
}
