/**
 * Offline base layer: Natural Earth 1:110m coastlines, bundled so the map
 * draws without a network connection. Natural Earth is public domain;
 * attribution is courteous rather than required.
 */

import type { LatLon } from "./geo.ts"
import { COASTLINE_110M } from "./coastline-data.ts"

export const BASE_ATTRIBUTION = "Coastlines: Natural Earth (public domain)"

let cache: LatLon[][] | undefined

/** Coastline polylines, longitudes −180 to 180. Decoded once and shared. */
export function coastlines(): readonly LatLon[][] {
  if (cache) return cache
  cache = COASTLINE_110M.split(";").map((encoded) => {
    const values = encoded.split(",").map(Number)
    const line: LatLon[] = []
    let lon = 0
    let lat = 0
    for (let i = 0; i + 1 < values.length; i += 2) {
      lon += values[i]
      lat += values[i + 1]
      line.push({ lat: lat / 100, lon: lon / 100 })
    }
    return line
  })
  return cache
}
