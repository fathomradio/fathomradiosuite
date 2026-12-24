// How busy each band is, counted from the spots that are there now.

import { BANDS } from "./bandmap.ts"
import type { SpotRow } from "./bus.ts"

export type BandCount = { band: string; /** Reported by the suite's own apps, heard here. */ here: number; /** By other feeds only. */ others: number }

/** One for each band that has a spot, in the order of the bands. A station counts once on a band. */
export function bandCounts(spots: readonly Pick<SpotRow, "band" | "call" | "sources">[]): BandCount[] {
  const seen = new Map<string, Map<string, boolean>>()
  for (const s of spots) {
    if (!s.band) continue
    const calls = seen.get(s.band) ?? new Map<string, boolean>()
    calls.set(s.call, calls.get(s.call) === true || s.sources.includes("suite"))
    seen.set(s.band, calls)
  }
  const order = Object.keys(BANDS)
  const at = (band: string) => (order.indexOf(band) + order.length + 1) % (order.length + 1)
  return [...seen].sort(([a], [b]) => at(a) - at(b)).map(([band, calls]) => {
    const here = [...calls.values()].filter(Boolean).length
    return { band, here, others: calls.size - here }
  })
}

/** `20M: 12 stations, 3 of them heard here` */
export const countText = ({ band, here, others }: BandCount) => `${band}: ${here + others} station${here + others === 1 ? "" : "s"}, ${here} of them heard here`
