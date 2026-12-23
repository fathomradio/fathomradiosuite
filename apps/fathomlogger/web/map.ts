import { buildStationList, type MapObservation } from "@fathom/map/stations"
import { parseLocator } from "@fathom/map/geo"
import type { Row, QslSource } from "./api.ts"
import { placeGrid } from "./activations.ts"
import { spotKey, type SpotRow } from "./bus.ts"
import { trafficOf } from "./mapview.ts"

/** Said of a spot that is placed by an earlier contact, since it may be elsewhere today. */
export const FROM_LOG = "grid from your log"

/** Said of a spot placed by the park or summit it named. */
export const FROM_PLACE = "grid of the park or summit"

export function logMap(contacts: Row[], spots: SpotRow[], sources: QslSource[], grid: string | null | undefined, now: number, own?: string | null) {
  const home = grid ? parseLocator(grid)?.center : undefined
  const observations: MapObservation[] = contacts.map(row => {
    const confirmed = row.confirmations?.some(source => sources.includes(source))
    return {
      sourceId: String(row.id),
      label: row.call,
      observedAt: `${row.date}T${row.time.slice(0, 2)}:${row.time.slice(2, 4)}:00Z`,
      layer: confirmed ? "confirmed" : "worked",
      ...(confirmed && { confirmed: true }),
      locator: row.grid || undefined,
      source: [row.band, row.mode].filter(Boolean).join(" "),
      band: row.band, mode: row.mode,
    }
  })
  for (const spot of spots) {
    const place = placeGrid(spot)
    observations.push({
      sourceId: spotKey(spot), layer: "spots", label: spot.call, traffic: trafficOf(spot, own), observedAt: spot.heardMs,
      locator: spot.grid || place || spot.logGrid || undefined, frequencyHz: spot.freqHz, mode: spot.mode,
      // A park names its place itself. An earlier contact may have been made elsewhere.
      ...(!spot.grid && !place && spot.logGrid ? { estimated: true } : {}),
      source: [spot.reporter, ...(place ? [FROM_PLACE] : !spot.grid && spot.logGrid ? [FROM_LOG] : []), ...spot.activations.map((a) => a.reference ?? a.program)].join(", "),
    })
  }
  return { home, rows: buildStationList(observations, { home, now, freshSeconds: 1800 }) }
}
