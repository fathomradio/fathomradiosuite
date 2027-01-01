/**
 * Map projections and the line work drawn on them. Pure functions with no
 * DOM, so headless clients and tests can use them.
 *
 * Projected coordinates are unitless. Mercator spans x and y in −1 to 1
 * (latitude clipped at ±85.0511°, where the square closes). The azimuthal
 * equidistant projection is a unit disk centred on home: the radius is the
 * central angle divided by π, so the antipode lies on the rim. North is up
 * (negative y) in both.
 */

import {
  EARTH_RADIUS_KM,
  centralAngle,
  destination,
  isValidPosition,
  normalizeLon,
  path,
  solarElevation,
  solarPosition,
  type LatLon,
} from "./geo.ts"

const DEG = Math.PI / 180
const RAD = 180 / Math.PI

/** Mercator closes into a square at this latitude. */
export const MERCATOR_MAX_LAT = 85.05112878

export interface Point {
  x: number
  y: number
}

export type Projection =
  | { kind: "mercator"; centerLon?: number }
  | { kind: "azimuthal"; home: LatLon }

/** Project a position. Returns `undefined` only for the exact antipode in the azimuthal view, which has no single place on the rim. */
export function project(projection: Projection, p: LatLon): Point | undefined {
  if (projection.kind === "mercator") {
    const lat = Math.max(-MERCATOR_MAX_LAT, Math.min(MERCATOR_MAX_LAT, p.lat))
    // Keep both edges: −180 maps to the left edge and 180 to the right.
    let lon = p.lon - (projection.centerLon ?? 0)
    if (lon > 180 + 1e-9) lon -= 360
    else if (lon < -180 - 1e-9) lon += 360
    return { x: lon / 180, y: -Math.log(Math.tan(Math.PI / 4 + (lat * DEG) / 2)) / Math.PI }
  }
  const result = path(projection.home, p)
  if (result.undefinedReason === "antipodal") return undefined
  if (result.undefinedReason === "coincident") return { x: 0, y: 0 }
  const rho = result.distanceKm / EARTH_RADIUS_KM / Math.PI
  // A home on a pole has no bearing; use longitude so meridians stay
  // straight (north pole: 0° runs down, south pole: 0° runs up).
  const bearing = result.bearing ?? (projection.home.lat > 0 ? 180 - p.lon : p.lon)
  return { x: rho * Math.sin(bearing * DEG), y: -rho * Math.cos(bearing * DEG) }
}

/** Position under a projected point, or `undefined` outside the map. */
export function unproject(projection: Projection, q: Point): LatLon | undefined {
  if (projection.kind === "mercator") {
    if (Math.abs(q.x) > 1 || Math.abs(q.y) > 1) return undefined
    const lat = (2 * Math.atan(Math.exp(-q.y * Math.PI)) - Math.PI / 2) * RAD
    return { lat, lon: normalizeLon(q.x * 180 + (projection.centerLon ?? 0)) }
  }
  const rho = Math.hypot(q.x, q.y)
  if (rho > 1) return undefined
  const bearing = Math.atan2(q.x, -q.y) * RAD
  return destination(projection.home, (bearing + 360) % 360, rho * Math.PI * EARTH_RADIUS_KM)
}

/**
 * Project a polyline, breaking it wherever consecutive points jump across the
 * map (the Mercator edge, or the azimuthal rim near the antipode).
 */
export function projectLine(projection: Projection, points: readonly LatLon[], maxJump = 0.5): Point[][] {
  const runs: Point[][] = []
  let run: Point[] = []
  for (const p of points) {
    const q = project(projection, p)
    const last = run[run.length - 1]
    if (!q || (last && Math.hypot(q.x - last.x, q.y - last.y) > maxJump)) {
      if (run.length > 1) runs.push(run)
      run = []
    }
    if (q) run.push(q)
  }
  if (run.length > 1) runs.push(run)
  return runs
}

/** SVG path data for projected runs, in `scale` units per projected unit. */
export function toPathData(runs: readonly Point[][], scale = 1, digits = 2): string {
  const f = (v: number) => (v * scale).toFixed(digits)
  return runs.map((run) => run.map((p, i) => `${i ? "L" : "M"}${f(p.x)} ${f(p.y)}`).join("")).join("")
}

function range(from: number, to: number, step: number): number[] {
  const out: number[] = []
  for (let v = from; v <= to + 1e-9; v += step) out.push(Math.round(v * 1e6) / 1e6)
  return out
}

function meridian(lon: number, south = -90, north = 90, step = 2): LatLon[] {
  return range(south, north, step).map((lat) => ({ lat, lon }))
}

function parallel(lat: number, west = -180, east = 180, step = 2): LatLon[] {
  return range(west, east, step).map((lon) => ({ lat, lon }))
}

/** Meridians and parallels every `stepDeg` degrees, as polylines. */
export function graticule(stepDeg = 30): LatLon[][] {
  const lines: LatLon[][] = []
  for (const lon of range(-180, 180 - stepDeg, stepDeg)) lines.push(meridian(lon))
  for (const lat of range(-90 + stepDeg, 90 - stepDeg, stepDeg)) lines.push(parallel(lat))
  return lines
}

/** The equator, tropics and polar circles for the given axial tilt. */
export function majorParallels(tilt = 23.44): { name: string; lat: number; line: LatLon[] }[] {
  return [
    { name: "Arctic Circle", lat: 90 - tilt },
    { name: "Tropic of Cancer", lat: tilt },
    { name: "Equator", lat: 0 },
    { name: "Tropic of Capricorn", lat: -tilt },
    { name: "Antarctic Circle", lat: -(90 - tilt) },
  ].map((p) => ({ ...p, line: parallel(p.lat) }))
}

/**
 * Maidenhead boundaries: `1` for fields (20° × 10°), `2` for squares
 * (2° × 1°). Squares can be limited to `bounds` to keep the line count low.
 */
export function maidenheadLines(
  pairs: 1 | 2,
  bounds = { south: -90, west: -180, north: 90, east: 180 },
): LatLon[][] {
  const [w, h] = pairs === 1 ? [20, 10] : [2, 1]
  const west = Math.floor((bounds.west + 180) / w) * w - 180
  const south = Math.floor((bounds.south + 90) / h) * h - 90
  const lines: LatLon[][] = []
  for (const lon of range(west, bounds.east, w)) lines.push(meridian(lon, bounds.south, bounds.north, Math.min(2, h / 2)))
  for (const lat of range(south, bounds.north, h)) {
    if (lat > -90 && lat < 90) lines.push(parallel(lat, bounds.west, bounds.east, Math.min(2, w / 4)))
  }
  return lines
}

/** Rings at `distancesKm` around `center`, as closed polylines. */
export function rangeRings(center: LatLon, distancesKm: readonly number[], points = 180): LatLon[][] {
  return distancesKm
    .filter((d) => d > 0 && d < Math.PI * EARTH_RADIUS_KM)
    .map((d) => range(0, 360, 360 / points).map((b) => destination(center, b, d)))
}

/** Sun-elevation thresholds that bound each twilight level. */
export const TWILIGHT = [
  { level: 1, name: "civil", below: 0 },
  { level: 2, name: "nautical", below: -6 },
  { level: 3, name: "astronomical", below: -12 },
  { level: 4, name: "night", below: -18 },
] as const

/** 0 day, 1 civil, 2 nautical, 3 astronomical twilight, 4 night. */
export function darkness(elevation: number): 0 | 1 | 2 | 3 | 4 {
  if (elevation > 0) return 0
  if (elevation > -6) return 1
  if (elevation > -12) return 2
  if (elevation > -18) return 3
  return 4
}

export interface ShadeRun {
  south: number
  north: number
  west: number
  east: number
  level: 1 | 2 | 3 | 4
}

/**
 * Night shading sampled on a `stepDeg` grid and merged into runs of equal
 * darkness along each latitude band, at most `maxRunDeg` wide so each run
 * stays a simple shape in the azimuthal view. Works in any projection and in polar
 * day or night, because each cell is tested on its own.
 */
export function nightShade(utc: Date, stepDeg = 3, maxRunDeg = 30): ShadeRun[] {
  const runs: ShadeRun[] = []
  for (let south = -90; south < 90; south += stepDeg) {
    const north = Math.min(90, south + stepDeg)
    let current: ShadeRun | undefined
    for (let west = -180; west < 180; west += stepDeg) {
      const east = Math.min(180, west + stepDeg)
      const level = darkness(solarElevation({ lat: (south + north) / 2, lon: (west + east) / 2 }, utc))
      if (current && current.level === level && east - current.west <= maxRunDeg) {
        current.east = east
      } else {
        if (current) runs.push(current)
        current = level === 0 ? undefined : { south, north, west, east, level }
      }
    }
    if (current) runs.push(current)
  }
  return runs
}

/** The part of an outline east (`side` 1) or west (`side` -1) of a meridian. */
function clipLon(ring: readonly LatLon[], at: number, side: 1 | -1): LatLon[] {
  const out: LatLon[] = []
  ring.forEach((p, i) => {
    const q = ring[(i + ring.length - 1) % ring.length]!
    const [inP, inQ] = [(p.lon - at) * side >= 0, (q.lon - at) * side >= 0]
    if (inP !== inQ) out.push({ lat: q.lat + ((p.lat - q.lat) * (at - q.lon)) / (p.lon - q.lon), lon: at })
    if (inP) out.push(p)
  })
  return out
}

/**
 * Where the sun is lower than `below` degrees, as strips along the latitudes
 * whose ends follow the exact edge, so the edge is smooth at any zoom. Each
 * strip is a closed outline at most `maxRunDeg` wide and does not cross
 * the edge at `edgeLon`. Correct in polar day and night.
 */
export function darkStrips(utc: Date, below: number, edgeLon = -180, stepDeg = 2, maxRunDeg = 30): LatLon[][] {
  const { subsolar } = solarPosition(utc)
  const rad = Math.PI / 180
  const decl = subsolar.lat * rad
  // Degrees of longitude from noon to the edge: 0 all dark, 180 all light.
  const half = (lat: number): number => {
    const phi = Math.max(-89.999, Math.min(89.999, lat)) * rad
    const c = (Math.sin(below * rad) - Math.sin(phi) * Math.sin(decl)) / (Math.cos(phi) * Math.cos(decl))
    return Math.acos(Math.max(-1, Math.min(1, c))) / rad
  }
  const out: LatLon[][] = []
  // The longitude of noon, counted east from the map's left edge.
  const noon = ((subsolar.lon - edgeLon) % 360 + 360) % 360
  // The edge turns sharply where it reaches its farthest north and south, so
  // the steps are close there.
  const tips = [subsolar.lat + 90 - below, subsolar.lat - 90 + below, 90 + below - subsolar.lat, -90 - below - subsolar.lat]
  const lats = new Set<number>([90])
  for (let lat = -90; lat < 90; lat += stepDeg) lats.add(lat)
  for (const tip of tips) for (const off of [0, 0.02, 0.1, 0.25, 0.5, 1, 1.5, 2.2, 3]) for (const lat of [tip - off, tip + off]) if (Math.abs(lat) < 90) lats.add(lat)
  const steps = [...lats].sort((a, b) => a - b)
  for (let i = 1; i < steps.length; i++) {
    const [south, north] = [steps[i - 1]!, steps[i]!]
    if (north - south < 1e-9) continue
    const [hs, hn] = [half(south), half(north)]
    if (hs >= 180 && hn >= 180) continue
    // The dark part runs from dusk to the next dawn. Again one turn earlier, for the part left of noon.
    for (const turn of [0, -360]) {
      const [ws, wn, es, en] = [noon + hs + turn, noon + hn + turn, noon + 360 - hs + turn, noon + 360 - hn + turn]
      const pieces = Math.max(1, Math.ceil(Math.max(es - ws, en - wn) / maxRunDeg))
      for (let piece = 0; piece < pieces; piece++) {
        const line = (lat: number, a: number, b: number) => Array.from({ length: 7 }, (_, k) => ({ lat, lon: a + ((b - a) * (piece + k / 6)) / pieces }))
        const ring = clipLon(clipLon([...line(south, ws, es), ...line(north, wn, en).reverse()], 0, 1), 360, -1)
        if (ring.length < 3) continue
        const outline = ring.map((p) => ({ lat: p.lat, lon: edgeLon + p.lon }))
        out.push([...outline, outline[0]!])
      }
    }
  }
  return out
}

/**
 * SVG path of where the sun is lower than `below` degrees, for a fill with
 * the `evenodd` rule. On the round map that is one circle on the earth, or
 * all outside it when the far side of the earth is dark.
 */
export function darkPath(projection: Projection, utc: Date, below: number, scale = 1): string {
  if (projection.kind === "mercator") {
    const edge = (projection.centerLon ?? 0) - 180
    return darkStrips(utc, below, edge, 2, 180).map((strip) => toPathData([strip.map((p) => project(projection, p)!)], scale) + "Z").join("")
  }
  const { subsolar } = solarPosition(utc)
  const midnight = { lat: -subsolar.lat, lon: normalizeLon(subsolar.lon + 180) }
  const far = { lat: -projection.home.lat, lon: normalizeLon(projection.home.lon + 180) }
  const ring = (center: LatLon, km: number, points: number) => range(0, 360, 360 / points).flatMap((b) => project(projection, destination(center, b, km)) ?? [])
  const edge = toPathData([ring(midnight, (90 + below) * DEG * EARTH_RADIUS_KM, 1440)], scale) + "Z"
  if (solarElevation(far, utc) >= below) return edge
  const rim = range(0, 360, 2).map((a) => ({ x: Math.sin(a * DEG), y: -Math.cos(a * DEG) }))
  return toPathData([rim], scale) + "Z" + edge
}

/** Outline of a latitude/longitude box, densified so it curves correctly in any projection. */
export function boxOutline(b: { south: number; west: number; north: number; east: number }, step = 2): LatLon[] {
  const lons = range(b.west, b.east, Math.min(step, b.east - b.west))
  const lats = range(b.south, b.north, Math.min(step, b.north - b.south))
  return [
    ...lons.map((lon) => ({ lat: b.south, lon })),
    ...lats.map((lat) => ({ lat, lon: b.east })),
    ...[...lons].reverse().map((lon) => ({ lat: b.north, lon })),
    ...[...lats].reverse().map((lat) => ({ lat, lon: b.west })),
  ]
}

/** Distance in km and bearing from home for a point, for the cursor readout. */
export function fromHome(home: LatLon, p: LatLon): { distanceKm: number; bearing: number | undefined } {
  const r = path(home, p)
  return { distanceKm: centralAngle(home, p) * EARTH_RADIUS_KM, bearing: r.bearing }
}

export interface ProjectionChoice {
  id: "mercator" | "mercator-home" | "azimuthal"
  label: string
  /** `undefined` when the choice needs a home position that is not set. */
  projection: Projection | undefined
  /** Why the choice is unavailable, when it is. */
  unavailable?: string
}

/**
 * The projections the operator can switch between. Both home-based views
 * need a valid home; without one they are offered but disabled with a
 * reason. Switching projection changes what the projected coordinates mean,
 * so callers reset the view to the whole map.
 */
export function projectionChoices(home: LatLon | undefined): ProjectionChoice[] {
  const valid = isValidPosition(home)
  const need = valid ? undefined : "Set a home locator first"
  return [
    { id: "mercator", label: "Mercator", projection: { kind: "mercator" } },
    {
      id: "mercator-home",
      label: "Mercator centered on home",
      projection: valid ? { kind: "mercator", centerLon: normalizeLon(home.lon) } : undefined,
      ...(need ? { unavailable: need } : {}),
    },
    {
      id: "azimuthal",
      label: "Azimuthal from home",
      projection: valid ? { kind: "azimuthal", home: { lat: home.lat, lon: normalizeLon(home.lon) } } : undefined,
      ...(need ? { unavailable: need } : {}),
    },
  ]
}

/** Which choice a projection is, for showing the current selection. */
export function projectionChoiceId(projection: Projection): ProjectionChoice["id"] {
  if (projection.kind === "azimuthal") return "azimuthal"
  return projection.centerLon === undefined ? "mercator" : "mercator-home"
}
