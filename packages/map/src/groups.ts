/**
 * Markers that lie on each other, as one with a count. Only markers the app
 * calls alike are joined, such as those of one entity. Pure functions with no
 * DOM.
 */

import { project, type Point, type Projection } from "./projection.ts"
import type { StationRow } from "./stations.ts"

export interface MarkerGroup {
  /** The marker that is drawn: the highest rank, then the newest. */
  top: StationRow
  /** All of them, `top` first. */
  rows: StationRow[]
  at: Point
}

/** The lowest rank first, as the last one drawn lies on top. */
export const byRank = (rows: readonly StationRow[]): StationRow[] =>
  rows.some((r) => r.observation.rank !== undefined) ? [...rows].sort((a, b) => (a.observation.rank ?? 0) - (b.observation.rank ?? 0)) : [...rows]

/**
 * The groups of two or more markers within `near` of the top one, in the
 * units of `project`. `alike` names what a marker belongs to, or nothing for
 * one that always stands alone.
 */
export function groupMarkers(rows: readonly StationRow[], projection: Projection, near: number, alike: (row: StationRow) => string | undefined): MarkerGroup[] {
  const first = [...rows].sort((a, b) => (b.observation.rank ?? 0) - (a.observation.rank ?? 0) || (b.observedAt ?? -Infinity) - (a.observedAt ?? -Infinity))
  const groups = new Map<string, MarkerGroup[]>()
  for (const row of first) {
    const name = alike(row)
    const at = name === undefined || row.location.kind === "unknown" ? undefined : project(projection, row.location.position)
    if (name === undefined || !at) continue
    const some = groups.get(name) ?? []
    const group = some.find((g) => Math.hypot(g.at.x - at.x, g.at.y - at.y) <= near)
    if (group) group.rows.push(row)
    else some.push({ top: row, rows: [row], at })
    groups.set(name, some)
  }
  return [...groups.values()].flat().filter((g) => g.rows.length > 1)
}
