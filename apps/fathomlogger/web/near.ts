// The listed parks and summits near the operator.
import type { MapObservation } from "@fathom/map/stations"
import type { NearRow } from "./api.ts"
import { ownRefs } from "./outings.ts"

export const RADII = [10, 25, 50, 100, 250, 500] as const
/** Close enough that a visit may count for two. A list has one point for a park, not its border. */
export const BESIDE_KM = 10

const KEY = "fathomlogger.map.places"
type Store = Pick<Storage, "getItem" | "setItem">
/** How far around the operator the map shows listed places, or 0. Off until the operator turns it on. */
export function readPlaces(store: Store = localStorage): number {
  const km = Number(store.getItem(KEY))
  return RADII.some((r) => r === km) ? km : 0
}
export const savePlaces = (km: number, store: Store = localStorage) => store.setItem(KEY, String(km))

export const isSummit = (reference: string) => reference.includes("/")

/** What the log has with a place. */
export function placeHistory(p: Pick<NearRow, "days" | "worked">): string {
  const parts = [p.days ? `activated on ${p.days === 1 ? "1 day" : `${p.days} days`}` : "", p.worked ? `worked ${p.worked === 1 ? "once" : `${p.worked} times`}` : ""].filter(Boolean)
  return parts.join(", ") || "not in your log"
}

/** The own reference with a place added or taken out. A contact has parks or one summit, not both. */
export function withPlace(myRef: string, reference: string, on: boolean): string {
  const now = ownRefs(myRef).filter((r) => r !== reference)
  if (!on) return now.join(",")
  return isSummit(reference) ? reference : [...now.filter((r) => !isSummit(r)), reference].join(",")
}

/** Parks so near that the operator may be in them too. Only at a park, and only those not named yet. */
export function maybeAlso(rows: NearRow[], myRef: string): NearRow[] {
  const mine = ownRefs(myRef)
  return mine.length && !mine.some(isSummit) ? rows.filter((p) => !isSummit(p.reference) && p.km <= BESIDE_KM && !mine.includes(p.reference)) : []
}

export const placeMarks = (rows: NearRow[], now: number): MapObservation[] =>
  rows.map((p) => ({
    sourceId: p.reference, layer: "places", label: p.reference, observedAt: now, position: { lat: p.lat, lon: p.lon },
    source: [p.name, p.area, placeHistory(p)].filter(Boolean).join(", "),
    style: p.days || p.worked ? {} : { hollow: true },
  }))
