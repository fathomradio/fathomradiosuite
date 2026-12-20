/**
 * Antenna pointing requests (station API 1.6). A request is built only from
 * an explicit operator action, such as `PointButton`; selecting an item never
 * builds one. The station relays it and moves nothing: the rotator
 * controller run by the station owner decides. DOM-free.
 */

import type { StationRow } from "./stations.ts"

/** The `request` of a `point_request` event. */
export interface PointRequestJson {
  request_id: string
  target: string
  azimuth_deg: number
  elevation_deg?: number
  lat?: number
  lon?: number
  long_path?: boolean
}

export type PointRequestResult = { request: PointRequestJson } | { unavailable: string }

/**
 * A request to point at a row from home, short path unless `longPath`.
 * Unavailable, with a reason to show, when there is no home, no location, or
 * no single bearing (the target is at home or its antipode, or home is at
 * a pole).
 */
export function pointRequest(
  row: StationRow,
  options: { requestId: string; longPath?: boolean },
): PointRequestResult {
  const loc = row.location
  if (loc.kind === "unknown") return { unavailable: "No position for this item" }
  if (row.distanceKm === undefined) return { unavailable: "Set a home locator first" }
  const bearing = options.longPath ? row.longPathBearing : row.bearing
  if (bearing === undefined || !Number.isFinite(bearing)) {
    const why = {
      antipodal: "No single bearing to the antipode",
      "origin-at-pole": "Bearings are not defined from a pole",
      coincident: "The target is at home",
    } as const
    return { unavailable: row.bearingUndefined ? why[row.bearingUndefined] : "No bearing to this item" }
  }
  if (!options.requestId.trim()) return { unavailable: "Missing request id" }
  const azimuth = Math.round(bearing * 10) / 10
  const round = (v: number) => Math.round(v * 1e4) / 1e4
  return {
    request: {
      request_id: options.requestId,
      target: loc.kind === "area" ? `${row.observation.label} ${loc.locator}` : row.observation.label,
      azimuth_deg: azimuth >= 360 ? 0 : azimuth,
      lat: round(loc.position.lat),
      lon: round(loc.position.lon),
      ...(options.longPath ? { long_path: true } : {}),
    },
  }
}
