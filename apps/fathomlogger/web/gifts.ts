// The gift route of December: a sleigh that reaches each country at the
// midnight of the sun there, from the date line westward. All of it is worked
// out here, and nothing is fetched.

import type { MapViewProps } from "@fathom/map"
import { countries, type Region } from "@fathom/map/places"
import { destination, path, type LatLon } from "@fathom/map/geo"

type PaintedRegion = NonNullable<MapViewProps["regions"]>[number]

export type Stop = { region: Region; at: LatLon; ms: number }

const KEY = "fathomlogger.gifts"
type Store = Pick<Storage, "getItem" | "setItem">
/** Off until the operator turns it on. */
export const readGifts = (store: Store = localStorage) => store.getItem(KEY) === "on"
export const saveGifts = (on: boolean, store: Store = localStorage) => store.setItem(KEY, on ? "on" : "off")

/** It is offered in December only. */
export const inSeason = (now: number) => new Date(now).getUTCMonth() === 11

/** The middle of the largest part, by its box. */
function middle({ rings }: Region): LatLon {
  let best = { size: -1, at: { lat: 0, lon: 0 } }
  for (const ring of rings) {
    const [lats, lons] = [ring.map((p) => p.lat), ring.map((p) => p.lon)]
    const [south, north, west, east] = [Math.min(...lats), Math.max(...lats), Math.min(...lons), Math.max(...lons)]
    const size = (north - south) * (east - west)
    if (size > best.size) best = { size, at: { lat: (south + north) / 2, lon: (west + east) / 2 } }
  }
  return best.at
}

const routes = new Map<number, Stop[]>()
/** Every country but Antarctica, in the order of its midnight at the start of 25 December. */
export function route(year: number): Stop[] {
  let stops = routes.get(year)
  if (!stops) {
    const midnight = Date.UTC(year, 11, 25)
    stops = countries().filter((c) => c.code !== "AQ").map((region) => {
      const at = middle(region)
      return { region, at, ms: midnight - at.lon * 240_000 }
    }).sort((a, b) => a.ms - b.ms)
    routes.set(year, stops)
  }
  return stops
}

export type Gifts = {
  /** Null before it leaves and when it is over. */
  at: LatLon | null
  done: Stop[]
  next: Stop | null
  leaves: number
}

export function giftsAt(now: number): Gifts {
  const stops = route(new Date(now).getUTCFullYear())
  const n = stops.filter((s) => s.ms <= now).length
  const [last, next] = [stops[n - 1], stops[n] ?? null]
  // From one stop to the next along the great circle.
  const way = last && next ? path(last.at, next.at) : null
  const part = last && next ? (now - last.ms) / (next.ms - last.ms || 1) : 0
  return { at: way && last ? destination(last.at, way.bearing ?? 0, way.distanceKm * part) : null, done: stops.slice(0, n), next, leaves: stops[0]!.ms }
}

/** `2 days`, `3 h 5 min` or `4 min`. */
export function waitText(ms: number): string {
  const m = Math.max(0, Math.ceil(ms / 60_000))
  return m >= 2 * 1440 ? `${Math.floor(m / 1440)} days` : m >= 60 ? `${Math.floor(m / 60)} h ${m % 60} min` : `${m} min`
}

/** What stands under the map. */
export function giftText(g: Gifts, now: number): string {
  const all = route(new Date(now).getUTCFullYear()).length
  const clock = (ms: number) => new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })
  if (!g.next) return `All ${g.done.length} stops made. Happy holidays and 73!`
  if (!g.done.length) return `The sleigh leaves in ${waitText(g.leaves - now)}, on 24 December at ${clock(g.leaves)} by your clock. ${all} stops, first ${g.next.region.name}`
  return `${g.done.length} of ${all} stops made. Next: ${g.next.region.name} in ${waitText(g.next.ms - now)}, at ${clock(g.next.ms)} by your clock`
}

/** A ring of `degrees` around a place, wider in longitude toward the poles. */
function disc({ lat, lon }: LatLon, degrees: number): LatLon[] {
  const wide = degrees / Math.max(0.2, Math.cos((lat * Math.PI) / 180))
  return Array.from({ length: 25 }, (_, n) => ({
    lat: Math.min(89, Math.max(-89, lat + degrees * Math.sin((n * Math.PI) / 12))),
    lon: Math.min(180, Math.max(-180, lon + wide * Math.cos((n * Math.PI) / 12))),
  }))
}

/** Countries that were visited, the next one, and the sleigh. */
export function giftRegions(g: Gifts): PaintedRegion[] {
  return [
    ...g.done.map(({ region }) => ({ region, title: `${region.name}: visited`, color: "#2f9e58", opacity: 0.3 })),
    ...(g.next ? [{ region: g.next.region, title: `${g.next.region.name}: next stop`, color: "#d64545", opacity: 0.45 }] : []),
    ...(g.at ? [{ region: { code: "sleigh", name: "The sleigh", rings: [disc(g.at, 2.5)] }, title: "The sleigh", color: "#d61f1f", opacity: 1 }] : []),
  ]
}
