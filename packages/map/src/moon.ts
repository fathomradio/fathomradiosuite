/**
 * The Moon for the map: the sublunar point and the Moon's azimuth and
 * elevation from home, for EME and moonrise planning. DOM-free.
 *
 * Position from the main periodic terms of Meeus, "Astronomical Algorithms"
 * (2nd ed.), chapter 47. The terms left out add at most 0.023° in
 * longitude or latitude and 51 km in distance, and nutation and ΔT are
 * ignored: all far smaller than the Moon's 0.5° disc. A 51 km distance
 * error moves the parallax by under 0.0002°. The look angles from home
 * include parallax, which reaches 1° at the horizon.
 */

import { EARTH_RADIUS_KM, isValidPosition, normalizeLon, type LatLon } from "./geo.ts"

const DEG = Math.PI / 180
const RAD = 180 / Math.PI

// [D, M, M', F, longitude 1e-6°, distance 1e-3 km]
const LR: readonly (readonly [number, number, number, number, number, number])[] = [
  [0, 0, 1, 0, 6288774, -20905355],
  [2, 0, -1, 0, 1274027, -3699111],
  [2, 0, 0, 0, 658314, -2955968],
  [0, 0, 2, 0, 213618, -569925],
  [0, 1, 0, 0, -185116, 48888],
  [0, 0, 0, 2, -114332, -3149],
  [2, 0, -2, 0, 58793, 246158],
  [2, -1, -1, 0, 57066, -152138],
  [2, 0, 1, 0, 53322, -170733],
  [2, -1, 0, 0, 45758, -204586],
  [0, 1, -1, 0, -40923, -129620],
  [1, 0, 0, 0, -34720, 108743],
  [0, 1, 1, 0, -30383, 104755],
  [2, 0, 0, -2, 15327, 10321],
  [0, 0, 1, 2, -12528, 0],
  [0, 0, 1, -2, 10980, 79661],
  [4, 0, -1, 0, 10675, -34782],
  [0, 0, 3, 0, 10034, -23210],
  [4, 0, -2, 0, 8548, -21636],
  [2, 1, -1, 0, -7888, 24208],
  [2, 1, 0, 0, -6766, 30824],
  [1, 0, -1, 0, -5163, -8379],
  [1, 1, 0, 0, 4987, -16675],
  [2, -1, 1, 0, 4036, -12831],
  [2, 0, 2, 0, 3994, -10445],
  [4, 0, 0, 0, 3861, -11650],
  [2, 0, -3, 0, 3665, 14403],
  [0, 1, -2, 0, -2689, -7003],
  [2, 0, -1, 2, -2602, 0],
  [2, -1, -2, 0, 2390, 10056],
  [1, 0, 1, 0, -2348, 6322],
  [2, -2, 0, 0, 2236, -9884],
]

// [D, M, M', F, latitude 1e-6°]
const B: readonly (readonly [number, number, number, number, number])[] = [
  [0, 0, 0, 1, 5128122],
  [0, 0, 1, 1, 280602],
  [0, 0, 1, -1, 277693],
  [2, 0, 0, -1, 173237],
  [2, 0, -1, 1, 55413],
  [2, 0, -1, -1, 46271],
  [2, 0, 0, 1, 32573],
  [0, 0, 2, 1, 17198],
  [2, 0, 1, -1, 9266],
  [0, 0, 2, -1, 8822],
  [2, -1, 0, -1, 8216],
  [2, 0, -2, -1, 4324],
  [2, 0, 1, 1, 4200],
  [2, 1, 0, -1, -3359],
  [2, -1, -1, 1, 2463],
  [2, -1, 0, 1, 2211],
  [2, -1, -1, -1, 2065],
  [0, 1, -1, -1, -1870],
  [4, 0, -1, -1, 1828],
  [0, 1, 0, 1, -1794],
]

function wrap360(deg: number): number {
  return ((deg % 360) + 360) % 360
}

export interface LunarPosition {
  /** Point where the Moon is overhead, seen from the Earth's centre. */
  sublunar: LatLon
  /** Distance between the centres of the Earth and the Moon, km. */
  distanceKm: number
  /** Geocentric ecliptic longitude and latitude, degrees (mean equinox of date). */
  eclipticLon: number
  eclipticLat: number
  /** Geocentric right ascension and declination, degrees. */
  rightAscension: number
  declination: number
}

/** The Moon's geocentric position at a UTC instant. */
export function lunarPosition(utc: Date): LunarPosition {
  const ms = utc.getTime()
  if (!Number.isFinite(ms)) throw new RangeError("invalid date")
  const n = (ms - Date.UTC(2000, 0, 1, 12)) / 86_400_000
  const t = n / 36_525
  const lp = wrap360(218.3164477 + 481267.88123421 * t)
  const d = wrap360(297.8501921 + 445267.1114034 * t) * DEG
  const m = wrap360(357.5291092 + 35999.0502909 * t) * DEG
  const mp = wrap360(134.9633964 + 477198.8675055 * t) * DEG
  const f = wrap360(93.272095 + 483202.0175233 * t) * DEG
  const a1 = (119.75 + 131.849 * t) * DEG
  const a2 = (53.09 + 479264.29 * t) * DEG
  const a3 = (313.45 + 481266.484 * t) * DEG
  const e = 1 - 0.002516 * t - 0.0000074 * t * t
  const scale = (mTimes: number) => (Math.abs(mTimes) === 2 ? e * e : Math.abs(mTimes) === 1 ? e : 1)

  let sl = 0
  let sr = 0
  for (const [cd, cm, cmp, cf, l, r] of LR) {
    const arg = cd * d + cm * m + cmp * mp + cf * f
    sl += l * scale(cm) * Math.sin(arg)
    sr += r * scale(cm) * Math.cos(arg)
  }
  let sb = 0
  for (const [cd, cm, cmp, cf, b] of B) {
    sb += b * scale(cm) * Math.sin(cd * d + cm * m + cmp * mp + cf * f)
  }
  const lpr = lp * DEG
  sl += 3958 * Math.sin(a1) + 1962 * Math.sin(lpr - f) + 318 * Math.sin(a2)
  sb +=
    -2235 * Math.sin(lpr) +
    382 * Math.sin(a3) +
    175 * Math.sin(a1 - f) +
    175 * Math.sin(a1 + f) +
    127 * Math.sin(lpr - mp) -
    115 * Math.sin(lpr + mp)

  const eclipticLon = wrap360(lp + sl / 1e6)
  const eclipticLat = sb / 1e6
  const distanceKm = 385000.56 + sr / 1000

  const eps = (23.4392911 - 0.0130042 * t) * DEG
  const lam = eclipticLon * DEG
  const bet = eclipticLat * DEG
  const rightAscension = wrap360(
    Math.atan2(Math.sin(lam) * Math.cos(eps) - Math.tan(bet) * Math.sin(eps), Math.cos(lam)) * RAD,
  )
  const declination =
    Math.asin(Math.sin(bet) * Math.cos(eps) + Math.cos(bet) * Math.sin(eps) * Math.sin(lam)) * RAD
  const siderealDeg = wrap360(280.46061837 + 360.98564736629 * n)
  return {
    sublunar: { lat: declination, lon: normalizeLon(rightAscension - siderealDeg) },
    distanceKm,
    eclipticLon,
    eclipticLat,
    rightAscension,
    declination,
  }
}

export interface LunarLook {
  /** Degrees clockwise from true north. */
  azimuth: number
  /** Degrees above the geometric horizon, seen from `home` (with parallax). */
  elevation: number
  /** Distance from `home` to the Moon's centre, km. */
  rangeKm: number
  /** The Moon's centre is below the horizon. */
  belowHorizon: boolean
  /** Above the horizon but under `lowDeg`, where ground and obstructions matter. */
  low: boolean
}

/**
 * Where the Moon is from `home` at `utc`. The Earth is a sphere here, which
 * moves the answer by under 0.2°. `lowDeg` (default 10°) sets the low
 * elevation warning.
 */
export function lunarLook(home: LatLon, utc: Date, lowDeg = 10): LunarLook {
  if (!isValidPosition(home)) throw new RangeError("invalid home position")
  const { sublunar, distanceKm } = lunarPosition(utc)
  const vec = (p: LatLon, r: number) => [
    r * Math.cos(p.lat * DEG) * Math.cos(p.lon * DEG),
    r * Math.cos(p.lat * DEG) * Math.sin(p.lon * DEG),
    r * Math.sin(p.lat * DEG),
  ]
  const moon = vec(sublunar, distanceKm)
  const site = vec(home, EARTH_RADIUS_KM)
  const v = moon.map((c, i) => c - site[i])
  const phi = home.lat * DEG
  const lam = home.lon * DEG
  const east = -Math.sin(lam) * v[0] + Math.cos(lam) * v[1]
  const north = -Math.sin(phi) * Math.cos(lam) * v[0] - Math.sin(phi) * Math.sin(lam) * v[1] + Math.cos(phi) * v[2]
  const up = Math.cos(phi) * Math.cos(lam) * v[0] + Math.cos(phi) * Math.sin(lam) * v[1] + Math.sin(phi) * v[2]
  const rangeKm = Math.hypot(east, north, up)
  const elevation = Math.asin(up / rangeKm) * RAD
  return {
    azimuth: wrap360(Math.atan2(east, north) * RAD),
    elevation,
    rangeKm,
    belowHorizon: elevation < 0,
    low: elevation >= 0 && elevation < lowDeg,
  }
}
