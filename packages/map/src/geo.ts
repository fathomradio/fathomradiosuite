/**
 * Offline map geometry: Maidenhead cells, great-circle range and bearing,
 * short and long paths, antimeridian splitting and the solar terminator.
 *
 * Nothing here touches the network, the DOM or a radio. The earth is a sphere
 * with the IUGG mean radius, which is within about 0.5 % of the ellipsoid and
 * is the usual convention for amateur range and beam headings.
 */

export const EARTH_RADIUS_KM = 6371.0088

/** Half the circumference: the longest short path, in kilometres. */
export const HALF_CIRCUMFERENCE_KM = Math.PI * EARTH_RADIUS_KM

export interface LatLon {
  /** Degrees north, −90 to 90. */
  lat: number
  /** Degrees east, −180 to 180. */
  lon: number
}

export interface Bounds {
  south: number
  west: number
  north: number
  east: number
}

/** A parsed Maidenhead locator. The position is the centre of the cell. */
export interface GridCell {
  /** Normalized text: fields upper case, subsquares lower case. */
  locator: string
  /** 1 to 4 pairs: field, square, subsquare, extended square. */
  pairs: 1 | 2 | 3 | 4
  center: LatLon
  bounds: Bounds
  /** Cell size in degrees. */
  width: number
  height: number
}

const DEG = Math.PI / 180
const RAD = 180 / Math.PI

/** Longitude and latitude size of each pair, in degrees. */
const PAIR_SIZE: ReadonlyArray<readonly [number, number]> = [
  [20, 10],
  [2, 1],
  [2 / 24, 1 / 24],
  [2 / 240, 1 / 240],
]

const PAIR_PATTERN = [/^[A-R]{2}$/, /^[0-9]{2}$/, /^[A-X]{2}$/, /^[0-9]{2}$/]

function pairValue(pair: string, index: number): [number, number] {
  if (index % 2 === 1) return [pair.charCodeAt(0) - 48, pair.charCodeAt(1) - 48]
  return [pair.charCodeAt(0) - 65, pair.charCodeAt(1) - 65]
}

/**
 * Parse a 2, 4, 6 or 8 character Maidenhead locator. Returns `undefined` for
 * anything else, including surrounding text and odd lengths. A callsign is
 * never a locator.
 */
export function parseLocator(text: string): GridCell | undefined {
  const raw = text.trim().toUpperCase()
  if (raw.length < 2 || raw.length > 8 || raw.length % 2 !== 0) return undefined
  const pairs = raw.length / 2
  let west = -180
  let south = -90
  let width = 360
  let height = 180
  for (let i = 0; i < pairs; i++) {
    const pair = raw.slice(i * 2, i * 2 + 2)
    if (!PAIR_PATTERN[i]!.test(pair)) return undefined
    const [x, y] = pairValue(pair, i)
    ;[width, height] = PAIR_SIZE[i]!
    west += x * width
    south += y * height
  }
  const locator =
    raw.slice(0, 4) + raw.slice(4, 6).toLowerCase() + raw.slice(6, 8)
  return {
    locator,
    pairs: pairs as GridCell["pairs"],
    center: { lat: south + height / 2, lon: west + width / 2 },
    bounds: { south, west, north: south + height, east: west + width },
    width,
    height,
  }
}

/** True when the text is a whole 2, 4, 6 or 8 character locator. */
export function isLocator(text: string): boolean {
  return parseLocator(text) !== undefined
}

/** Wrap a longitude into [−180, 180). */
export function normalizeLon(lon: number): number {
  // Leave in-range values untouched so reported coordinates are not altered.
  if (lon >= -180 && lon < 180) return Object.is(lon, -0) ? 0 : lon
  const wrapped = ((((lon + 180) % 360) + 360) % 360) - 180
  return Object.is(wrapped, -0) ? 0 : wrapped
}

/** True for finite coordinates inside the usual ranges. */
export function isValidPosition(p: Partial<LatLon> | undefined): p is LatLon {
  return (
    p !== undefined &&
    typeof p.lat === "number" &&
    typeof p.lon === "number" &&
    Number.isFinite(p.lat) &&
    Number.isFinite(p.lon) &&
    Math.abs(p.lat) <= 90 &&
    Math.abs(p.lon) <= 180
  )
}

/**
 * The locator of the cell containing a position, to the given number of
 * pairs (default 3, six characters). The north pole and the antimeridian
 * belong to the last row and first column.
 */
export function toLocator(p: LatLon, pairs: 1 | 2 | 3 | 4 = 3): string {
  if (!isValidPosition(p)) throw new RangeError("position out of range")
  let x = normalizeLon(p.lon) + 180
  let y = Math.min(p.lat + 90, 180 - 1e-9)
  let out = ""
  for (let i = 0; i < pairs; i++) {
    const [w, h] = PAIR_SIZE[i]!
    const cx = Math.min(Math.floor(x / w + 1e-9), i % 2 === 1 ? 9 : i === 0 ? 17 : 23)
    const cy = Math.min(Math.floor(y / h + 1e-9), i % 2 === 1 ? 9 : i === 0 ? 17 : 23)
    x -= cx * w
    y -= cy * h
    if (i % 2 === 1) out += String(cx) + String(cy)
    else if (i === 0) out += String.fromCharCode(65 + cx, 65 + cy)
    else out += String.fromCharCode(97 + cx, 97 + cy)
  }
  return out
}

/**
 * Central angle between two points, radians. Uses atan2 of the cross and dot
 * products, which stays accurate for coincident and antipodal points.
 */
export function centralAngle(a: LatLon, b: LatLon): number {
  const va = toVec(a)
  const vb = toVec(b)
  const c = cross(va, vb)
  return Math.atan2(Math.hypot(c[0], c[1], c[2]), va[0] * vb[0] + va[1] * vb[1] + va[2] * vb[2])
}

/** Why a bearing has no single value. */
export type BearingUndefined = "coincident" | "antipodal" | "origin-at-pole"

export interface PathResult {
  /** Short-path distance, kilometres. */
  distanceKm: number
  /** Long-path distance, kilometres. */
  longPathKm: number
  /** Initial short-path bearing, degrees true from north, 0 to <360. */
  bearing: number | undefined
  /** Initial long-path bearing: the reciprocal of the short path. */
  longPathBearing: number | undefined
  /** Set when the bearings are undefined. */
  undefinedReason?: BearingUndefined
}

/** Points closer than this (≈ 1 m) are coincident. */
const COINCIDENT_RAD = 1e-3 / EARTH_RADIUS_KM

/**
 * Short and long path between two stations. Bearings are left undefined,
 * with a reason, when every direction is equally valid: the same point,
 * antipodes, or an origin on a pole.
 */
export function path(from: LatLon, to: LatLon): PathResult {
  const angle = centralAngle(from, to)
  const distanceKm = angle * EARTH_RADIUS_KM
  const longPathKm = 2 * HALF_CIRCUMFERENCE_KM - distanceKm
  let reason: BearingUndefined | undefined
  if (angle < COINCIDENT_RAD) reason = "coincident"
  else if (Math.PI - angle < COINCIDENT_RAD) reason = "antipodal"
  else if (90 - Math.abs(from.lat) < 1e-9) reason = "origin-at-pole"
  if (reason) {
    return { distanceKm, longPathKm, bearing: undefined, longPathBearing: undefined, undefinedReason: reason }
  }
  const bearing = initialBearing(from, to)
  return { distanceKm, longPathKm, bearing, longPathBearing: (bearing + 180) % 360 }
}

function initialBearing(a: LatLon, b: LatLon): number {
  const p1 = a.lat * DEG
  const p2 = b.lat * DEG
  const dl = (b.lon - a.lon) * DEG
  const y = Math.sin(dl) * Math.cos(p2)
  const x = Math.cos(p1) * Math.sin(p2) - Math.sin(p1) * Math.cos(p2) * Math.cos(dl)
  const deg = Math.atan2(y, x) * RAD
  const out = (deg + 360) % 360
  return out >= 360 - 1e-12 ? 0 : out
}

type Vec3 = [number, number, number]

function toVec(p: LatLon): Vec3 {
  const lat = p.lat * DEG
  const lon = p.lon * DEG
  return [Math.cos(lat) * Math.cos(lon), Math.cos(lat) * Math.sin(lon), Math.sin(lat)]
}

function fromVec(v: Vec3): LatLon {
  const [x, y, z] = v
  const lat = Math.atan2(z, Math.hypot(x, y)) * RAD
  // At a pole longitude is arbitrary; report 0 so output is stable.
  const lon = Math.hypot(x, y) < 1e-12 ? 0 : Math.atan2(y, x) * RAD
  return { lat, lon: normalizeLon(lon) }
}

function cross(a: Vec3, b: Vec3): Vec3 {
  return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

function unit(v: Vec3): Vec3 {
  const n = Math.hypot(v[0], v[1], v[2])
  return [v[0] / n, v[1] / n, v[2] / n]
}

/**
 * Points along the great circle from `from` to `to`, inclusive. `long`
 * follows the long path. Undefined bearings (coincident, antipodal or polar
 * origin) yield `undefined` because no single path exists. The result is a
 * list of polylines, already split at the antimeridian.
 */
export function greatCirclePath(
  from: LatLon,
  to: LatLon,
  options: { long?: boolean; stepKm?: number } = {},
): LatLon[][] | undefined {
  const result = path(from, to)
  if (result.undefinedReason === "coincident" || result.undefinedReason === "antipodal") return undefined
  const a = toVec(from)
  const b = toVec(to)
  const angle = centralAngle(from, to)
  // Unit tangent at A pointing toward B along the short path.
  const normal = unit(cross(a, b))
  const tangent = cross(normal, a)
  const sweep = options.long ? -(2 * Math.PI - angle) : angle
  const stepRad = (options.stepKm ?? 100) / EARTH_RADIUS_KM
  const steps = Math.max(2, Math.ceil(Math.abs(sweep) / stepRad))
  const points: LatLon[] = []
  for (let i = 0; i <= steps; i++) {
    const t = (sweep * i) / steps
    const c = Math.cos(t)
    const s = Math.sin(t)
    points.push(fromVec([c * a[0] + s * tangent[0], c * a[1] + s * tangent[1], c * a[2] + s * tangent[2]]))
  }
  // Land exactly on the destination rather than on accumulated rounding.
  points[points.length - 1] = { lat: to.lat, lon: normalizeLon(to.lon) }
  return splitAtAntimeridian(points)
}

/**
 * Break a polyline wherever consecutive points are more than 180° of
 * longitude apart, inserting the crossing at ±180 on both sides so each piece
 * can be drawn on a flat map without a line across the whole world.
 */
export function splitAtAntimeridian(points: readonly LatLon[]): LatLon[][] {
  const out: LatLon[][] = []
  let current: LatLon[] = []
  for (let i = 0; i < points.length; i++) {
    const p = points[i]!
    if (i > 0) {
      const prev = points[i - 1]!
      const dLon = p.lon - prev.lon
      if (Math.abs(dLon) > 180) {
        const east = dLon < 0 // crossing eastward over +180
        const prevUnwrapped = prev.lon
        const nextUnwrapped = east ? p.lon + 360 : p.lon - 360
        const edge = east ? 180 : -180
        const f = (edge - prevUnwrapped) / (nextUnwrapped - prevUnwrapped)
        const lat = prev.lat + f * (p.lat - prev.lat)
        current.push({ lat, lon: edge })
        out.push(current)
        current = [{ lat, lon: -edge }]
      }
    }
    current.push(p)
  }
  if (current.length > 0) out.push(current)
  return out.filter((line) => line.length >= 2)
}

/** Point reached by travelling `distanceKm` from `from` on `bearing`. */
export function destination(from: LatLon, bearing: number, distanceKm: number): LatLon {
  const d = distanceKm / EARTH_RADIUS_KM
  const t = bearing * DEG
  const p1 = from.lat * DEG
  const l1 = from.lon * DEG
  const p2 = Math.asin(Math.sin(p1) * Math.cos(d) + Math.cos(p1) * Math.sin(d) * Math.cos(t))
  const l2 = l1 + Math.atan2(Math.sin(t) * Math.sin(d) * Math.cos(p1), Math.cos(d) - Math.sin(p1) * Math.sin(p2))
  return { lat: p2 * RAD, lon: normalizeLon(l2 * RAD) }
}

export interface SolarPosition {
  /** Point where the sun is overhead. */
  subsolar: LatLon
  /** Solar declination, degrees. */
  declination: number
  /** Equation of time, minutes. */
  equationOfTime: number
}

/**
 * The subsolar point for a UTC instant, from the low-precision solar
 * coordinates in the Astronomical Almanac (section C, "Sun"). Good to about
 * 0.01° for 1950–2050, well inside the width of the twilight band drawn as
 * the greyline.
 */
export function solarPosition(utc: Date): SolarPosition {
  const ms = utc.getTime()
  if (!Number.isFinite(ms)) throw new RangeError("invalid date")
  // Days from J2000.0 (2000-01-01 12:00 TT; UT is close enough here).
  const n = (ms - Date.UTC(2000, 0, 1, 12)) / 86_400_000
  const meanLon = wrap360(280.46 + 0.9856474 * n)
  const anomaly = (357.528 + 0.9856003 * n) * DEG
  const eclipticLon = (meanLon + 1.915 * Math.sin(anomaly) + 0.02 * Math.sin(2 * anomaly)) * DEG
  const obliquity = (23.439 - 0.0000004 * n) * DEG
  const rightAscension = wrap360(
    Math.atan2(Math.cos(obliquity) * Math.sin(eclipticLon), Math.cos(eclipticLon)) * RAD,
  )
  const declination = Math.asin(Math.sin(obliquity) * Math.sin(eclipticLon)) * RAD
  const siderealDeg = wrap360(280.46061837 + 360.98564736629 * n)
  let eot = meanLon - rightAscension
  eot = ((((eot + 180) % 360) + 360) % 360) - 180
  return {
    subsolar: { lat: declination, lon: normalizeLon(rightAscension - siderealDeg) },
    declination,
    equationOfTime: eot * 4,
  }
}

function wrap360(deg: number): number {
  return ((deg % 360) + 360) % 360
}

/** Sun elevation above the geometric horizon, degrees. */
export function solarElevation(p: LatLon, utc: Date): number {
  const { subsolar } = solarPosition(utc)
  return 90 - centralAngle(p, subsolar) * RAD
}

/**
 * True when the sun is above the given elevation (default 0°, the geometric
 * horizon). Works everywhere, including polar day and polar night, because
 * it does not depend on a sunrise or sunset existing.
 */
export function isDaylight(p: LatLon, utc: Date, elevation = 0): boolean {
  return solarElevation(p, utc) > elevation
}

/**
 * The terminator as polylines split at the antimeridian: every point where
 * the sun is at `elevation` degrees (0 for the geometric terminator, −6 for
 * the edge of civil twilight). Drawn as a small circle around the antisolar
 * point, so it is correct at the equinoxes (when it runs through both poles)
 * and in polar day or night (when it never reaches a pole).
 */
export function terminator(utc: Date, options: { elevation?: number; points?: number } = {}): LatLon[][] {
  const { subsolar } = solarPosition(utc)
  const radiusKm = (90 - (options.elevation ?? 0)) * DEG * EARTH_RADIUS_KM
  const n = Math.max(8, options.points ?? 360)
  const ring: LatLon[] = []
  for (let i = 0; i <= n; i++) ring.push(destination(subsolar, (360 * i) / n, radiusKm))
  return splitAtAntimeridian(ring)
}
