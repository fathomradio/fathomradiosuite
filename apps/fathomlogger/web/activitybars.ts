// How busy each band is, counted from the spots that are there now.

import { BANDS } from "./bandmap.ts"
import type { SpotRow } from "./bus.ts"

export type BandCount = { band: string; /** Reported by the suite's own apps, heard here. */ here: number; /** By other feeds only. */ others: number; /** By receivers around the station, when that is asked for. */ around?: number }

/** From the longest wave to the shortest, and bands without a name here last. */
function inOrder(counts: BandCount[]): BandCount[] {
  const order = Object.keys(BANDS)
  const at = (band: string) => (order.indexOf(band) + order.length + 1) % (order.length + 1)
  return counts.sort((a, b) => at(a.band) - at(b.band))
}

/** One for each band that has a spot, in the order of the bands. A station counts once on a band. */
export function bandCounts(spots: readonly Pick<SpotRow, "band" | "call" | "sources">[]): BandCount[] {
  const seen = new Map<string, Map<string, boolean>>()
  for (const s of spots) {
    if (!s.band) continue
    const calls = seen.get(s.band) ?? new Map<string, boolean>()
    calls.set(s.call, calls.get(s.call) === true || s.sources.includes("suite"))
    seen.set(s.band, calls)
  }
  return inOrder([...seen].map(([band, calls]) => {
    const here = [...calls.values()].filter(Boolean).length
    return { band, here, others: calls.size - here }
  }))
}

/** The same with what is heard around the station, also on bands without a spot. `fits` says which modes count. */
export function withAround(counts: readonly BandCount[], stations: readonly { band: string; mode: string; call: string }[], fits: (mode: string) => boolean): BandCount[] {
  const calls = new Map<string, Set<string>>()
  for (const s of stations) if (fits(s.mode)) calls.set(s.band, (calls.get(s.band) ?? new Set()).add(s.call))
  const none = [...calls.keys()].filter((band) => !counts.some((c) => c.band === band)).map((band) => ({ band, here: 0, others: 0 }))
  return inOrder([...counts, ...none]).map((c) => ({ ...c, around: calls.get(c.band)?.size ?? 0 }))
}

/** `20M: 12 stations, 3 of them heard here${around === undefined ? "" : `, and ${around} heard around you`}` */
export const countText = ({ band, here, others, around }: BandCount) => `${band}: ${here + others} station${here + others === 1 ? "" : "s"}, ${here} of them heard here${around === undefined ? "" : `, and ${around} heard around you`}`
