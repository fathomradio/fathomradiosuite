// What the pass view works out from predictions. No DOM and no clock here:
// times are UTC Unix seconds and the caller supplies "now".
import type { MapObservation } from "@fathom/map/stations"

/** One predicted pass, as `Catalog.passes` in the WebAssembly package gives it. */
export interface Pass {
  satellite: number
  name: string
  start: number
  upAtStart: boolean
  startAzimuth: number
  end: number
  upAtEnd: boolean
  endAzimuth: number
  peak: number
  peakAzimuth: number
  peakElevation: number
  peakLat: number
  peakLon: number
  footprintKm: number
  /** Time, azimuth and elevation along the pass. */
  sky: [number, number, number][]
  /** Latitude and longitude below the satellite along the pass. */
  track: [number, number][]
}

/** Where a satellite is at one instant. */
export interface Position {
  utc: number
  azimuth: number
  elevation: number
  rangeKm: number
  rangeRateKmS: number
  altitudeKm: number
  /** Along the orbit, before the Earth's rotation is taken off. */
  speedKmS: number
  /** Direction the point below it moves, degrees from north. */
  heading: number
  /** Over the ground from the observer to the point below it. */
  groundKm: number
  lat: number
  lon: number
  footprintKm: number
}

export interface Settings {
  grid: string
  heightM: number
  maskDeg: number
  hours: number
  minPeak: number
  favourites: number[]
  onlyFavourites: boolean
  localTime: boolean
  /** The downlink the operator listens to on each satellite, Hz, by catalog number. */
  downlinks: Record<string, number>
  /** Calendar reminders: minutes before, and the lowest peak that reminds. */
  remindMin: number
  remindPeak: number
}

export const DEFAULTS: Settings = {
  grid: "", heightM: 0, maskDeg: 0, hours: 24, minPeak: 10, favourites: [], onlyFavourites: false, localTime: false,
  downlinks: {}, remindMin: 10, remindPeak: 30,
}

/** How long before a pass the page speaks up. */
export const LEAD_S = 300
/** More satellites than this are not searched at once. */
export const MAX_SEARCHED = 300

/** Downlinks a person may enter. */
export const MIN_HZ = 1e6
export const MAX_HZ = 100e9

const within = (v: unknown, low: number, high: number, other: number) =>
  typeof v === "number" && v >= low && v <= high ? v : other

/** Stored settings, with a default for anything missing or out of range. */
export function parseSettings(text: string | null): Settings {
  let v: Record<string, unknown> = {}
  try {
    const read: unknown = JSON.parse(text ?? "{}")
    if (read && typeof read === "object") v = read as Record<string, unknown>
  } catch { /* unreadable settings are the defaults */ }
  return {
    grid: typeof v.grid === "string" ? v.grid.slice(0, 8) : DEFAULTS.grid,
    heightM: within(v.heightM, -500, 10000, DEFAULTS.heightM),
    maskDeg: within(v.maskDeg, 0, 60, DEFAULTS.maskDeg),
    hours: within(v.hours, 1, 72, DEFAULTS.hours),
    minPeak: within(v.minPeak, 0, 90, DEFAULTS.minPeak),
    favourites: Array.isArray(v.favourites) ? v.favourites.filter(Number.isSafeInteger) : [],
    onlyFavourites: v.onlyFavourites === true,
    localTime: v.localTime === true,
    downlinks: Object.fromEntries(Object.entries(v.downlinks && typeof v.downlinks === "object" ? v.downlinks : {})
      .filter(([id, hz]) => /^\d+$/.test(id) && typeof hz === "number" && hz >= MIN_HZ && hz <= MAX_HZ)) as Record<string, number>,
    remindMin: within(v.remindMin, 0, 120, DEFAULTS.remindMin),
    remindPeak: within(v.remindPeak, 0, 90, DEFAULTS.remindPeak),
  }
}

/** Identifies a pass within one search. */
export const passKey = (p: Pass) => `${p.satellite}:${Math.round(p.peak)}`

/** The pass chosen earlier, also after a new search or newer elements moved it a little. */
export const findPass = (passes: readonly Pass[], chosen: Pass | null) =>
  chosen ? passes.find(p => p.satellite === chosen.satellite && Math.abs(p.peak - chosen.peak) < 600) : undefined

/** Passes still to come or under way, in the order they start. */
export const upcoming = (passes: readonly Pass[], now: number, minPeak: number, hours: number) =>
  passes
    .filter(p => p.end > now && p.start < now + hours * 3600 && p.peakElevation >= minPeak)
    .sort((a, b) => a.start - b.start || a.satellite - b.satellite)

/** The next pass of the satellite after (or before) the selected one, by name. */
export function step(passes: readonly Pass[], selected: Pass | undefined, by: 1 | -1): Pass | undefined {
  const first = new Map<number, Pass>()
  for (const p of passes) if (!first.has(p.satellite)) first.set(p.satellite, p)
  const order = [...first.values()].sort((a, b) => a.name.localeCompare(b.name) || a.satellite - b.satellite)
  const at = order.findIndex(p => p.satellite === selected?.satellite)
  return order[(at + by + order.length) % order.length]
}

/** Where a carrier sent at `hz` is heard, to first order. A receding satellite has a positive rate. */
export const heardHz = (hz: number, rangeRateKmS: number) => Math.round(hz * (1 - rangeRateKmS / 299_792.458))

const two = (n: number) => String(n).padStart(2, "0")

/** Date and time to the second, in UTC (with a Z) or the device's zone. */
export function clock(utc: number, local: boolean): string {
  const d = new Date(Math.round(utc) * 1000)
  if (!local) return d.toISOString().slice(0, 19).replace("T", " ") + "Z"
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())} ${two(d.getHours())}:${two(d.getMinutes())}:${two(d.getSeconds())}`
}

/** A length of time in words short enough for a list. */
export function span(seconds: number): string {
  const minutes = Math.round(seconds / 60)
  if (minutes < 1) return "under a minute"
  if (minutes < 60) return `${minutes} min`
  return `${Math.floor(minutes / 60)} h ${minutes % 60} min`
}

const POINTS = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"]
export const compass = (azimuth: number) => POINTS[Math.round(azimuth / 45) % 8]!

/** One line that reads well aloud. */
export function describePass(p: Pass, now: number, local: boolean): string {
  const rises = p.start <= now
    ? "up now"
    : `rises in ${span(p.start - now)} at ${clock(p.start, local)} in the ${compass(p.startAzimuth)}`
  const sets = p.upAtEnd ? "still up when the search ends" : `sets at ${clock(p.end, local)} in the ${compass(p.endAzimuth)}`
  return `${p.name}, ${rises}, peaks at ${Math.round(p.peakElevation)} degrees, ${sets}`
}

/** What just happened: a pass coming up, starting or ending in the last minute. Empty otherwise. */
export function notice(passes: readonly Pass[], now: number): string {
  const events: [number, string][] = passes.flatMap(p => {
    const list: [number, string][] = []
    if (!p.upAtStart) {
      list.push([p.start - LEAD_S, `${p.name} rises in ${LEAD_S / 60} minutes in the ${compass(p.startAzimuth)}, peaking at ${Math.round(p.peakElevation)} degrees`])
      list.push([p.start, `${p.name} is rising in the ${compass(p.startAzimuth)}`])
    }
    if (!p.upAtEnd) list.push([p.end, `${p.name} has set`])
    return list
  })
  return events
    .filter(([t]) => t <= now && t > now - 60)
    .sort((a, b) => a[0] - b[0])
    .map(([, text]) => text)
    .join(". ")
}

/** Sky chart position: the zenith is 0,0, the horizon is one from it, north is up. */
export function skyPoint(azimuth: number, elevation: number): [number, number] {
  const r = 1 - Math.max(0, Math.min(90, elevation)) / 90
  const a = (azimuth * Math.PI) / 180
  return [r * Math.sin(a), -r * Math.cos(a)]
}

/** Map items for the selected pass and for satellites at one instant. */
export function mapItems(pass: Pass | undefined, positions: readonly { id: number; name: string; at: Position }[]): MapObservation[] {
  const items: MapObservation[] = positions.map(({ id, name, at }) => ({
    sourceId: `now:${id}`,
    observedAt: at.utc * 1000,
    layer: "satellite",
    label: name,
    position: { lat: at.lat, lon: at.lon },
    footprintKm: at.footprintKm,
    predicted: true,
    source: "fathomsatellite",
  }))
  if (pass) items.push({
    sourceId: `pass:${passKey(pass)}`,
    observedAt: pass.peak * 1000,
    layer: "satellite",
    label: `${pass.name} peak`,
    position: { lat: pass.peakLat, lon: pass.peakLon },
    path: pass.track.map(([lat, lon]) => ({ lat, lon })),
    predicted: true,
    source: "fathomsatellite",
  })
  return items
}
