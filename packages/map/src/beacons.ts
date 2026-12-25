/**
 * The beacons of the NCDXF/IARU International Beacon Project and whose turn it
 * is. The list, the locators and the schedule are those published on
 * ncdxf.org. The clock of the computer decides whose turn it is: nothing is
 * received here, and a beacon may be off the air.
 */

import { parseLocator } from "./geo.ts"
import type { MapObservation } from "./stations.ts"

export interface Beacon {
  call: string
  /** The locator the project publishes. */
  locator: string
  place: string
}

/** In the order in which they send. */
export const BEACONS: readonly Beacon[] = [
  { call: "4U1UN", locator: "FN30as", place: "United Nations, New York" },
  { call: "VE8AT", locator: "CP38gh", place: "Canada" },
  { call: "W6WX", locator: "CM97bd", place: "United States" },
  { call: "KH6RS", locator: "BL10ts", place: "Hawaii" },
  { call: "ZL6B", locator: "RE78tw", place: "New Zealand" },
  { call: "VK6RBP", locator: "OF87av", place: "Australia" },
  { call: "JA2IGY", locator: "PM84jk", place: "Japan" },
  { call: "RR9O", locator: "NO14kx", place: "Russia" },
  { call: "VR2B", locator: "OL72bg", place: "Hong Kong" },
  { call: "4S7B", locator: "MJ96wv", place: "Sri Lanka" },
  { call: "ZS6DN", locator: "KG33xi", place: "South Africa" },
  { call: "5Z4B", locator: "KI88kv", place: "Kenya" },
  { call: "4X6TU", locator: "KM72jb", place: "Israel" },
  { call: "OH2B", locator: "KP20eh", place: "Finland" },
  { call: "CS3B", locator: "IM12jt", place: "Madeira" },
  { call: "LU4AA", locator: "GF05tj", place: "Argentina" },
  { call: "OA4B", locator: "FH17mw", place: "Peru" },
  { call: "YV5B", locator: "FK60nd", place: "Venezuela" },
]

/** Each beacon goes through these in turn. */
export const BEACON_BANDS: readonly { band: string; hz: number }[] = [
  { band: "20m", hz: 14_100_000 },
  { band: "17m", hz: 18_110_000 },
  { band: "15m", hz: 21_150_000 },
  { band: "12m", hz: 24_930_000 },
  { band: "10m", hz: 28_200_000 },
]

/** How long a beacon has one frequency. */
export const BEACON_TURN_MS = 10_000

/** Who has each of the bands at `now`, in the order of the bands. */
export function beaconsNow(now: number): { beacon: Beacon; band: string; hz: number }[] {
  const turn = Math.floor(now / BEACON_TURN_MS)
  const n = BEACONS.length
  return BEACON_BANDS.map((b, i) => ({ ...b, beacon: BEACONS[(((turn - i) % n) + n) % n] }))
}

/**
 * Every beacon as a mark, on the layer `beacons`. One whose turn it is has the
 * band beside it, and the others are hollow. With `band`, only its turn counts,
 * and a band without beacons gives none.
 */
export function beaconMarks(now: number, band = ""): MapObservation[] {
  if (band && !BEACON_BANDS.some((b) => b.band === band.toLowerCase())) return []
  const turns = beaconsNow(now).filter((t) => !band || t.band === band.toLowerCase())
  return BEACONS.map((beacon) => {
    const turn = turns.find((t) => t.beacon === beacon)
    return {
      sourceId: `beacon:${beacon.call}`,
      layer: "beacons",
      label: beacon.call,
      observedAt: Math.floor(now / BEACON_TURN_MS) * BEACON_TURN_MS,
      // As a point: the square of a locator this long is too small to see.
      position: parseLocator(beacon.locator)!.center,
      precisionKm: 5,
      locator: beacon.locator,
      mode: "CW",
      source: `NCDXF/IARU beacon, ${beacon.place}`,
      ...(turn ? { frequencyHz: turn.hz, band: turn.band, text: turn.band, rank: 1, style: { color: "var(--color-amber)" } } : { style: { hollow: true } }),
    }
  })
}
