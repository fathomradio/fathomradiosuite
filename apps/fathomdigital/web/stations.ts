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
  place: Place | null
  status: string | null
  weather: Weather | null
  telemetry: Telemetry | null
}

export type Stations = ReadonlyMap<string, Station>

export const NONE: Stations = new Map()

const MAX = 1000

/** Take in what a packet changed. The newest is last. */
export function hearStation(all: Stations, news: Extract<Heard, { type: "station" }>): Stations {
  const next = new Map(all)
  next.delete(news.key)
  if (news.station) next.set(news.key, news.station)
  if (next.size > MAX) next.delete(next.keys().next().value!)
  return next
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

const length = (km: number, units: Units) => {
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
  return facts
}

export function telemetryFacts(t: Telemetry): Fact[] {
  return [
    ...t.readings.map((r): Fact => [r.name, `${short(r.value, 3)}${r.unit ? ` ${r.unit}` : ""}`]),
    ...t.switches.map((s): Fact => [s.name, s.label ? (s.on ? s.label : `not ${s.label}`) : s.on ? "1" : "0"]),
  ]
}

/** One line under the name in the list. */
export function summary(s: Station): string {
  const kind = s.place?.symbol_name ?? (s.what === "station" ? "" : s.what)
  return [kind, s.reported_by && `reported by ${s.reported_by}`, s.gateway && `through ${s.gateway}`, s.place?.comment || s.status].filter(Boolean).join(" · ")
}
