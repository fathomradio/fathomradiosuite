// SPDX-License-Identifier: GPL-2.0-or-later

/** Lengths, speeds and temperatures in the units the operator chose. No DOM here. */
export type Units = "metric" | "imperial"

/** As Settings names them, in every app. */
export const UNIT_NAMES: Record<Units, string> = { metric: "Metric (km, m, °C)", imperial: "Imperial (miles, feet, °F)" }

/** What was kept, or metric for anything else. */
export const readUnits = (kept: unknown): Units => (kept === "imperial" ? "imperial" : "metric")

const MILE_KM = 1.609344
const FOOT_M = 0.3048

const number = (n: number, places: number) => n.toLocaleString("en-US", { maximumFractionDigits: places })
/** One decimal while the number is small enough to need it. */
const near = (n: number) => number(n, Math.abs(n) < 9.95 ? 1 : 0)

/** `850 m`, `4.2 km`, `1,234 km`, or `900 ft`, `2.6 mi`, `767 mi`. */
export function distanceText(km: number, units: Units): string {
  if (units === "imperial") return km < 0.4 ? `${number((km * 1000) / FOOT_M, 0)} ft` : `${near(km / MILE_KM)} mi`
  return km < 0.9995 ? `${number(km * 1000, 0)} m` : `${near(km)} km`
}

/** Above the ground or the sea: `120 m` or `394 ft`. */
export const heightText = (m: number, units: Units) =>
  units === "imperial" ? `${number(m / FOOT_M, 0)} ft` : `${number(m, 0)} m`

/** `72 km/h` or `45 mph`. */
export const speedText = (kmh: number, units: Units) =>
  units === "imperial" ? `${number(kmh / MILE_KM, 0)} mph` : `${number(kmh, 0)} km/h`

/** Of a satellite: `7.45 km/s` or `4.63 mi/s`. */
export const orbitSpeedText = (kms: number, units: Units) =>
  units === "imperial" ? `${(kms / MILE_KM).toFixed(2)} mi/s` : `${kms.toFixed(2)} km/s`

/** `21.5 °C` or `71 °F`. */
export const temperatureText = (c: number, units: Units) =>
  units === "imperial" ? `${number(c * 1.8 + 32, 0)} °F` : `${number(c, 1)} °C`
