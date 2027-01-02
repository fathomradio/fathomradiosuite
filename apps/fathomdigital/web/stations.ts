// The APRS stations heard since the program started, and words for them.

import { parseLocator, type LatLon } from "@fathom/map/geo"
import type { MapObservation } from "@fathom/map/stations"

import type { Heard } from "./api.ts"

export type Place = {
  heard_ms: number
  lat: number
  lon: number
  precision_km: number
  /** Blurred on purpose: this is the middle of an area. */
  blurred: boolean
  course_deg: number | null
  speed_knots: number | null
  altitude_m: number | null
  range_km: number | null
  symbol: string
  symbol_name: string | null
  comment: string
  /** Where it was before, oldest first. */
  track: [number, number][]
}

export type Weather = {
  heard_ms: number
  wind_from_deg: number | null
  wind_ms: number | null
  gust_ms: number | null
  temperature_c: number | null
  rain_hour_mm: number | null
  rain_day_mm: number | null
  rain_since_midnight_mm: number | null
  snow_day_mm: number | null
  humidity_percent: number | null
  pressure_hpa: number | null
  sunlight_wm2: number | null
  /** The codes of the program and the instrument, as sent. */
  equipment: string
}

export type Telemetry = {
  heard_ms: number
  sequence: string
  readings: { name: string; value: number; unit: string }[]
  switches: { name: string; label: string; on: boolean }[]
}

export type Station = {
  name: string
  what: "station" | "object" | "item"
  reported_by: string | null
  gateway: string | null
  first_heard_ms: number
  last_heard_ms: number
  reports: number
  /** Digipeated copies of them. */
  copies: number
  /** Digipeaters of the last report, with `*` after one that repeated it. */
  path: string[]
  place: Place | null
  status: string | null
  weather: Weather | null
  telemetry: Telemetry | null
}

/** From an earlier run of the program. */
type Before = Pick<Station, "first_heard_ms" | "reports" | "copies"> & { track: [number, number][] }
type Kept = Station & { before?: Before; /** Its last report came from a recording or a test signal, so it is not kept. */ trial?: boolean }

export type Stations = ReadonlyMap<string, Kept>

export const NONE: Stations = new Map()

const MAX = 1000

/** Take in what a packet changed. The newest is last. */
export function hearStation(all: Stations, news: Extract<Heard, { type: "station" }>, trial = false): Stations {
  const next = new Map(all)
  const old = next.get(news.key)
  next.delete(news.key)
  if (news.station) next.set(news.key, { ...joined(news.station, old), trial })
  if (next.size > MAX) next.delete(next.keys().next().value!)
  return next
}

const MAX_TRACK = 200

/** What is new, and what only the old one knew. */
function joined(s: Station, old: Kept | undefined): Kept {
  if (!old) return s
  const { before } = old
  const place = s.place ?? old.place
  return {
    ...s,
    before,
    first_heard_ms: before?.first_heard_ms ?? s.first_heard_ms,
    reports: s.reports + (before?.reports ?? 0),
    copies: s.copies + (before?.copies ?? 0),
    place: s.place && before?.track.length ? { ...s.place, track: [...before.track, ...s.place.track].slice(-MAX_TRACK) } : place,
    status: s.status ?? old.status,
    weather: s.weather ?? old.weather,
    telemetry: s.telemetry ?? old.telemetry,
  }
}

const KEY = "fathom.digital.stations"
const KEEP_MS = 24 * 3_600_000
/** Browsers keep about five million characters for the whole page. */
const MAX_KEPT = 2_000_000

/** Keep what was heard in the last day, on this computer only. */
export function saveStations(all: Stations, now: number, store: Pick<Storage, "setItem"> = localStorage) {
  let kept = [...all].filter(([, s]) => !s.trial && now - s.last_heard_ms <= KEEP_MS)
  for (;;) {
    const text = JSON.stringify(kept.map(([key, s]) => [key, { ...s, before: undefined, trial: undefined }]))
    if (text.length <= MAX_KEPT) {
      try {
        return store.setItem(KEY, text)
      } catch {
        // No room. The list is still there until the program ends.
        return
      }
    }
    // The newest are last.
    kept = kept.slice(Math.ceil(kept.length / 2))
  }
}

const isStation = (v: unknown): v is Station => {
  const s = v as Station | null
  return typeof s === "object" && s !== null && typeof s.name === "string" && typeof s.last_heard_ms === "number" && typeof s.first_heard_ms === "number" && typeof s.reports === "number" && Array.isArray(s.path)
    && (s.place === null || (typeof s.place === "object" && typeof s.place.lat === "number" && typeof s.place.lon === "number" && Array.isArray(s.place.track)))
}

export function readStations(now: number, store: Pick<Storage, "getItem"> = localStorage): Stations {
  let list: unknown
  try {
    list = JSON.parse(store.getItem(KEY) ?? "[]")
  } catch {
    return NONE
  }
  const all = new Map<string, Kept>()
  for (const entry of Array.isArray(list) ? list : []) {
    const [key, s] = Array.isArray(entry) ? entry : []
    if (typeof key !== "string" || !isStation(s) || now - s.last_heard_ms > KEEP_MS) continue
    const track: [number, number][] = s.place ? [...s.place.track, [s.place.lat, s.place.lon]] : []
    all.set(key, { ...s, before: { first_heard_ms: s.first_heard_ms, reports: s.reports, copies: s.copies, track } })
  }
  return all
}

export const AGES_MIN = [15, 60, 240, 1440, 0]
export const ageText = (min: number) => (min === 0 ? "Any time" : min < 60 ? `Last ${min} minutes` : min === 60 ? "Last hour" : `Last ${min / 60} hours`)

export type Units = "metric" | "imperial"

/** Heard not longer ago than `minutes`, or all with 0. */
export const recent = (all: Stations, minutes: number, now: number) =>
  [...all].filter(([, s]) => !minutes || now - s.last_heard_ms <= minutes * 60_000)

export function observation(key: string, s: Station): MapObservation {
  const o: MapObservation = {
    sourceId: key,
    layer: "aprs",
    label: s.name,
    // How old the position is, not the last packet.
    observedAt: s.place?.heard_ms ?? s.last_heard_ms,
    text: s.name,
  }
  if (!s.place) return o
  const { lat, lon, precision_km, track } = s.place
  o.position = { lat, lon }
  o.precisionKm = precision_km
  if (track.length) o.path = [...track.map(([lat, lon]) => ({ lat, lon })), { lat, lon }]
  if (s.what !== "station") o.style = { color: "var(--color-amber)" }
  return o
}

export const homeOf = (grid: string | undefined): LatLon | undefined => (grid ? parseLocator(grid)?.center : undefined)

const POINTS = ["N", "NNE", "NE", "ENE", "E", "ESE", "SE", "SSE", "S", "SSW", "SW", "WSW", "W", "WNW", "NW", "NNW"]
/** `225° SW` */
export const direction = (deg: number) => `${deg}° ${POINTS[Math.round(deg / 22.5) % 16]}`

const short = (n: number, places: number) => String(Number(n.toFixed(places)))

export const length = (km: number, units: Units) => {
  if (units === "imperial") return km < 0.4 ? `${Math.round(km * 3280.84)} ft` : `${short(km / 1.609344, km < 16 ? 1 : 0)} mi`
  return km < 1 ? `${Math.max(1, Math.round(km * 1000))} m` : `${short(km, km < 10 ? 1 : 0)} km`
}

export type Fact = [name: string, value: string]

/** Where it is and how it moves. */
export function placeFacts(p: Place, units: Units): Fact[] {
  const facts: Fact[] = [["Position", `${p.lat.toFixed(5)}, ${p.lon.toFixed(5)} ±${length(p.precision_km, units)}${p.blurred ? ", blurred by the sender" : ""}`]]
  if (p.speed_knots !== null) {
    const speed = units === "imperial" ? `${Math.round(p.speed_knots * 1.150779)} mph` : `${Math.round(p.speed_knots * 1.852)} km/h`
    facts.push(["Moving", p.course_deg === null ? speed : `${speed} toward ${direction(p.course_deg)}`])
  }
  if (p.altitude_m !== null) facts.push(["Altitude", units === "imperial" ? `${Math.round(p.altitude_m / 0.3048)} ft` : `${Math.round(p.altitude_m)} m`])
  if (p.range_km !== null) facts.push(["Radio range", length(p.range_km, units)])
  return facts
}

export function weatherFacts(w: Weather, units: Units): Fact[] {
  const us = units === "imperial"
  const wind = (ms: number) => (us ? `${Math.round(ms / 0.44704)} mph` : `${short(ms, 1)} m/s`)
  const rain = (mm: number) => (us ? `${short(mm / 25.4, 2)} in` : `${short(mm, 1)} mm`)
  const facts: Fact[] = []
  const add = (name: string, value: number | null, say: (n: number) => string) => value !== null && facts.push([name, say(value)])
  add("Temperature", w.temperature_c, (c) => (us ? `${Math.round(c * 1.8 + 32)} °F` : `${short(c, 1)} °C`))
  add("Wind", w.wind_ms, (ms) => (w.wind_from_deg === null ? wind(ms) : `${wind(ms)} from ${direction(w.wind_from_deg)}`))
  add("Gusts", w.gust_ms, wind)
  add("Humidity", w.humidity_percent, (p) => `${p}%`)
  add("Pressure", w.pressure_hpa, (p) => (us ? `${(p / 33.8639).toFixed(2)} inHg` : `${p.toFixed(1)} hPa`))
  add("Rain, last hour", w.rain_hour_mm, rain)
  add("Rain, last 24 hours", w.rain_day_mm, rain)
  add("Rain since midnight", w.rain_since_midnight_mm, rain)
  add("Snow, last 24 hours", w.snow_day_mm, rain)
  add("Sunlight", w.sunlight_wm2, (n) => `${n} W/m²`)
  if (w.equipment) facts.push(["Equipment", w.equipment])
  return facts
}

export function telemetryFacts(t: Telemetry): Fact[] {
  return [
    ...t.readings.map((r): Fact => [r.name, `${short(r.value, 3)}${r.unit ? ` ${r.unit}` : ""}`]),
    ...t.switches.map((s): Fact => [s.name, s.label ? (s.on ? s.label : `not ${s.label}`) : s.on ? "1" : "0"]),
  ]
}

/** `Heard directly` or who passed the last report on. */
export function wayText(path: string[]): string {
  const repeated = path.filter((p) => p.endsWith("*")).map((p) => p.slice(0, -1))
  return repeated.length ? `Repeated by ${repeated.join(", ")}` : "Heard directly"
}

/** One line under the name in the list. */
export function summary(s: Station): string {
  const kind = s.place?.symbol_name ?? (s.what === "station" ? "" : s.what)
  return [kind, s.reported_by && `reported by ${s.reported_by}`, s.gateway && `through ${s.gateway}`, s.place?.comment || s.status].filter(Boolean).join(" · ")
}
