// The street map: what the operator chose, and what is kept of it here.

import { parseStreets, type StreetChoice } from "@fathom/map/streets"
import { unproject, type Projection } from "@fathom/map/projection"
import type { ViewState } from "@fathom/map/view"
import type { StreetArea, StreetBounds, StreetEnd } from "./api.ts"

const KEY = "fathomlogger.map.streets"
type Store = Pick<Storage, "getItem" | "setItem">

export const readStreets = (store: Store = localStorage): StreetChoice => parseStreets(store.getItem(KEY))
export const saveStreets = (choice: StreetChoice, store: Store = localStorage) => store.setItem(KEY, JSON.stringify(choice))

export const megabytes = (bytes: number) => (bytes > 0 && bytes < 100_000 ? "under 0.1 MB" : `${(bytes / 1e6).toFixed(bytes < 1e7 ? 1 : 0)} MB`)

export const areaText = (a: StreetArea) => `${megabytes(a.bytes)}${a.have < a.of ? `, ${a.of - a.have} of ${a.of} pieces missing` : ""}`

/** What a Mercator map shows, or nothing on the circular one, which has no street map. */
export function boundsOf(projection: Projection, { center, zoom }: ViewState): StreetBounds | undefined {
  const reach = 1 / zoom
  const at = (y: number) => unproject(projection, { x: center.x, y: Math.min(1, Math.max(-1, y)) })
  const [north, south] = [at(center.y - reach), at(center.y + reach)]
  if (projection.kind !== "mercator" || !north || !south) return undefined
  return { south: south.lat, north: north.lat, west: north.lon - 180 * reach, east: north.lon + 180 * reach }
}

/** What came of a download. */
export function endText(end: StreetEnd, name: string): string {
  if (end.problem) return `${name} is not complete: ${end.problem}`
  if (end.stopped) return `Stopped. ${name} is not complete`
  if (end.cut) return `${name} is kept without some close detail, since one download has at most 50 MB. Zoom in and keep a smaller area for more`
  return `${name} is kept for use without internet`
}

/** Why the street map is not all there. */
export function streetNote(all: { round: boolean; offline: boolean; missing: number; problem: string }): string {
  if (all.round) return "The street map needs a Mercator map. Choose it under Projection"
  if (!all.missing) return ""
  if (all.offline) return "Part of this view is not kept on this computer, and FathomLogger is offline"
  return all.problem || "Asking for the street map…"
}
