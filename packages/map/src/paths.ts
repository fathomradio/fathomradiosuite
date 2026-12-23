/**
 * Lines between stations that call each other, that call the operator, or
 * that the operator hears. A line needs a place at both ends, and a callsign
 * gives none. Pure functions with no DOM.
 */

import type { LatLon } from "./geo.ts"
import type { StationRow } from "./stations.ts"

/** Whose traffic a line shows. Each is styled on its own in the map display. */
export type TrafficKind = "own" | "others" | "heard"

export interface TrafficPath {
  key: string
  kind: TrafficKind
  /** The station that sends. */
  from: LatLon
  to: LatLon
  /** One end was not reported but worked out. */
  estimated: boolean
  title: string
}

export interface TrafficOptions {
  home?: LatLon
  /** Which kinds are wanted. */
  kinds: readonly TrafficKind[]
  /** Most lines, newest first. More of them hide the map. */
  most?: number
}

const plain = (call: string) => call.trim().toUpperCase()

/**
 * The lines for live traffic. An observation with `traffic` was heard here,
 * so it gives a line from its station to home: `own` when it calls the
 * operator, else `heard`. One that calls a station whose place another
 * observation gives makes an `others` line to it.
 */
export function trafficPaths(rows: readonly StationRow[], { home, kinds, most = 100 }: TrafficOptions): TrafficPath[] {
  if (!kinds.length) return []
  const wanted = new Set(kinds)
  // The newest place of each call, as heard. A log contact may have been made elsewhere.
  const placed = new Map<string, StationRow>()
  const newest = rows
    .filter((r) => r.observation.traffic && r.location.kind !== "unknown")
    .sort((a, b) => (b.observedAt ?? -Infinity) - (a.observedAt ?? -Infinity))
  for (const row of newest) {
    const call = plain(row.observation.label)
    if (!placed.has(call)) placed.set(call, row)
  }
  const out = new Map<string, TrafficPath>()
  for (const row of newest) {
    if (out.size >= most) break
    const { label, traffic, calling, estimated = false } = row.observation
    const from = (row.location as { position: LatLon }).position
    const add = (kind: TrafficKind, to: LatLon, unsure: boolean, title: string) => {
      const key = `${kind}:${plain(label)}:${kind === "others" ? plain(calling!) : ""}`
      if (wanted.has(kind) && !out.has(key)) out.set(key, { key, kind, from, to, estimated: unsure, title })
    }
    if (traffic === "own") {
      if (home) add("own", home, estimated, `${label} calls you`)
      continue
    }
    if (home) add("heard", home, estimated, `${label}, heard here`)
    const other = calling === undefined ? undefined : placed.get(plain(calling))
    if (other && other !== row) {
      add("others", (other.location as { position: LatLon }).position, estimated || !!other.observation.estimated, `${label} calls ${calling}`)
    }
  }
  return [...out.values()]
}
