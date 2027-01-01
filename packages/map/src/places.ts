/**
 * What is at a place: the country, the state or province in the United States,
 * Canada and Australia, and the local time. All of it is bundled, so nothing is
 * fetched. The borders are public domain, and the outlines of the time zones
 * are from OpenStreetMap: show `TIMEZONES_ATTRIBUTION` beside a local time. The borders are coarse, up to some tens of kilometres off for
 * countries, and are no statement about who owns what. A country here is not
 * a DXCC entity, and a callsign never gives a place.
 */

import { isValidPosition, path, type LatLon } from "./geo.ts"
import { COUNTRIES, COUNTRIES_ARCS, STATES, STATES_ARCS, ZONES } from "./places-data.ts"
import { TIMEZONES, TIMEZONES_ARCS } from "./timezones-data.ts"

export const PLACES_ATTRIBUTION = "Borders: Natural Earth (public domain)"
/** The license asks for it wherever the outlines, or a time found with them, are shown. */
export const TIMEZONES_ATTRIBUTION = "Time zones: © OpenStreetMap contributors (ODbL)"

/** A country or a state with its outline. */
export interface Region {
  /** `US` or `US-CT`. Empty for the few countries without a code. */
  code: string
  name: string
  /** Closed outlines. One inside another is a hole. */
  rings: LatLon[][]
}

type Packed = readonly (readonly [string, string, string])[]
interface Outlines {
  arcs: LatLon[][]
  regions: Region[]
}

/** Decode what the scripts in `data` packed. */
export function unpack(arcText: string, packed: Packed): Outlines {
  const arcs = arcText.split(";").map((encoded) => {
    const values = encoded.split(",").map(Number)
    const line: LatLon[] = []
    let lon = 0
    let lat = 0
    for (let n = 0; n + 1 < values.length; n += 2) {
      const [east, north] = [values[n], values[n + 1]]
      // A long border along a parallel is a curve on most maps.
      const steps = n ? Math.max(1, Math.ceil(Math.max(Math.abs(east), Math.abs(north)) / 200)) : 1
      for (let s = 1; s <= steps; s++) line.push({ lat: (lat + (north * s) / steps) / 100, lon: (lon + (east * s) / steps) / 100 })
      lon += east
      lat += north
    }
    return line
  })
  const ring = (text: string) =>
    text.split(",").flatMap((word) => {
      const n = Number(word)
      // The end of one arc is the start of the next.
      return (n < 0 ? [...arcs[~n]].reverse() : arcs[n]).slice(1)
    })
  return { arcs, regions: packed.map(([code, name, rings]) => ({ code, name, rings: rings.split(";").map(ring) })) }
}

let countrySet: Outlines | undefined
let stateSet: Outlines | undefined
let zoneSet: Outlines | undefined
let zoneLines: LatLon[][] | undefined
const land = () => (countrySet ??= unpack(COUNTRIES_ARCS, COUNTRIES))
const inner = () => (stateSet ??= unpack(STATES_ARCS, STATES))
const clocks = () => (zoneSet ??= unpack(TIMEZONES_ARCS, TIMEZONES))

/** The countries, decoded once and shared. */
export const countries = (): readonly Region[] => land().regions
/** US states with the District of Columbia, Canadian provinces and territories, and Australian states. */
export const states = (): readonly Region[] => inner().regions
/** Every border once, as lines: those of the countries, or of the states and provinces. */
export const borders = (of: "countries" | "states"): readonly LatLon[][] => (of === "countries" ? land() : inner()).arcs

/**
 * The time zones on land and near its coasts. The code of each is one place in
 * it, and places that will keep the same time from now on are one zone.
 */
export const timezones = (): readonly Region[] => clocks().regions
/** The borders between time zones, each once. The edge along a coast is none. */
export function timezoneBorders(): readonly LatLon[][] {
  if (!zoneLines) {
    const uses = new Map<number, number>()
    for (const word of TIMEZONES.flatMap(([, , rings]) => rings.split(/[;,]/))) {
      const n = Number(word)
      uses.set(n < 0 ? ~n : n, (uses.get(n < 0 ? ~n : n) ?? 0) + 1)
    }
    zoneLines = clocks().arcs.filter((_, n) => uses.get(n) === 2)
  }
  return zoneLines
}

/**
 * The edge around regions taken together, without the borders between them.
 * The cut that the date line makes through one is no edge.
 */
export function edgeAround(regions: readonly Region[]): LatLon[][] {
  const key = (p: LatLon) => `${p.lat.toFixed(3)},${p.lon.toFixed(3)}`
  const both = (a: LatLon, b: LatLon) => [key(a), key(b)].sort().join(" ")
  const sides = new Map<string, number>()
  const pairs = regions.flatMap(({ rings }) => rings.map((ring) => ring.map((b, i) => [ring.at(i - 1)!, b] as const)))
  for (const [a, b] of pairs.flat()) sides.set(both(a, b), (sides.get(both(a, b)) ?? 0) + 1)
  const lines: LatLon[][] = []
  for (const ring of pairs) {
    let line: LatLon[] | undefined
    for (const [a, b] of ring) {
      if (sides.get(both(a, b)) !== 1 || (Math.abs(a.lon) === 180 && a.lon === b.lon)) line = undefined
      else if (line) line.push(b)
      else lines.push((line = [a, b]))
    }
  }
  return lines
}

/** Whether a position is inside a region. */
export function isInside({ rings }: Region, { lat, lon }: LatLon): boolean {
  let inside = false
  for (const ring of rings) {
    let a = ring.at(-1)!
    for (const b of ring) {
      if (a.lat > lat !== b.lat > lat && lon < ((b.lon - a.lon) * (lat - a.lat)) / (b.lat - a.lat) + a.lon) inside = !inside
      a = b
    }
  }
  return inside
}

interface Listed {
  id: string
  at: LatLon
  countries: string[]
  habits?: readonly [number, number]
}
let listed: Listed[] | undefined
const zones = () =>
  (listed ??= ZONES.split(";").map((row) => {
    const [id, lat, lon, codes] = row.split(" ")
    return { id, at: { lat: Number(lat), lon: Number(lon) }, countries: codes.split(",") }
  }))

/** Whose clock is shown for a place. */
export type PlaceZone =
  /** That of a place in the tz database. */
  | { kind: "listed"; id: string; name: string }
  /** At sea: whole hours by longitude, as ships keep it. */
  | { kind: "sea"; offsetHours: number }

export interface Place {
  country?: { code: string; name: string }
  state?: { code: string; name: string }
  zone: PlaceZone
}

/** Off a coast, a listed place this near still gives the time for an island that the outlines lack. */
const COAST_KM = 30

/** Minutes from UTC in January and July, the lower one being standard time. */
function habits(zone: Listed): readonly [number, number] {
  if (!zone.habits) {
    const [a, b] = [0, 6].map((month) => localTime(listing(zone), new Date(Date.UTC(2027, month, 1)))?.offsetMinutes ?? NaN)
    zone.habits = [a, b]
  }
  return zone.habits
}

const listing = ({ id }: Pick<Listed, "id">): PlaceZone => ({ kind: "listed", id, name: id.split("/").at(-1)!.replaceAll("_", " ") })

function nearest(at: LatLon, among: readonly Listed[]): { zone: Listed; km: number } {
  return among.map((zone) => ({ zone, km: path(at, zone.at).distanceKm })).reduce((a, b) => (b.km < a.km ? b : a))
}

/** The clock of an outline, named after a place in the country where there is one. */
function zoneIn(at: LatLon, area: Region, country: string | undefined): PlaceZone {
  const [winter, summer] = habits({ id: area.code, at, countries: [] })
  // An island that the outlines of countries lack is named after a place on it.
  const there = (z: Listed) => (country ? z.countries.includes(country) : path(at, z.at).distanceKm <= COAST_KM)
  const alike = zones().filter((z) => there(z) && habits(z)[0] === winter && habits(z)[1] === summer)
  if (!alike.length) return listing({ id: area.code })
  // Of the places with the same clock the list has the best known first.
  return listing(alike.find((z) => z.countries[0] === country) ?? alike[0]!)
}

/** What is at a position, or undefined when it is none. */
export function placeAt(at: LatLon): Place | undefined {
  if (!isValidPosition(at)) return undefined
  const state = states().find((r) => isInside(r, at))
  // The finer outline decides, as the coarse one cuts off capes and islands.
  const country = state ? countries().find((r) => r.code === state.code.slice(0, 2)) : countries().find((r) => isInside(r, at))
  const brief = (r: Region | undefined) => r && { code: r.code, name: r.name }
  const near = nearest(at, zones())
  const area = timezones().find((r) => isInside(r, at))
  const zone = area
    ? zoneIn(at, area, country?.code)
    : (country || near.km <= COAST_KM ? listing(near.zone) : { kind: "sea" as const, offsetHours: Math.round(at.lon / 15) || 0 })
  return { country: brief(country), state: brief(state), zone }
}

/** `UTC−5` or `UTC+5:45`. */
function offsetText(minutes: number): string {
  if (!minutes) return "UTC"
  const size = Math.abs(minutes)
  return `UTC${minutes < 0 ? "−" : "+"}${Math.floor(size / 60)}${size % 60 ? `:${String(size % 60).padStart(2, "0")}` : ""}`
}

export interface LocalTime {
  /** `2026-12-24` */
  date: string
  /** `14:05` */
  time: string
  /** Of the week, in English: `Thu`. */
  day: string
  offsetMinutes: number
  /** `UTC−5` */
  offset: string
}

/** The date and time there, with summer time, by the rules this computer has. Undefined when it does not know the zone. */
export function localTime(zone: PlaceZone, now: Date): LocalTime | undefined {
  let offsetMinutes: number
  if (zone.kind === "sea") offsetMinutes = zone.offsetHours * 60
  else {
    try {
      const parts = new Intl.DateTimeFormat("en-US", { timeZone: zone.id, hourCycle: "h23", year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "numeric", second: "numeric" }).formatToParts(now)
      const n = (type: string) => Number(parts.find((p) => p.type === type)?.value)
      const there = Date.UTC(n("year"), n("month") - 1, n("day"), n("hour"), n("minute"), n("second"))
      offsetMinutes = Math.round((there - now.getTime()) / 60_000)
    } catch {
      return undefined
    }
  }
  if (!Number.isFinite(offsetMinutes)) return undefined
  const there = new Date(now.getTime() + offsetMinutes * 60_000)
  const text = there.toISOString()
  return { date: text.slice(0, 10), time: text.slice(11, 16), day: ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][there.getUTCDay()], offsetMinutes, offset: offsetText(offsetMinutes) }
}

/** One line for a card: `Thu 2026-12-24 14:05, UTC−5, as in New York`. */
export function describeLocalTime(zone: PlaceZone, now: Date): string {
  const t = localTime(zone, now)
  if (!t) return "Local time not known"
  return `${t.day} ${t.date} ${t.time}, ${t.offset}, ${zone.kind === "sea" ? "ship's time by longitude" : `as in ${zone.name}`}`
}
