// In a contest the spot list, the tiles, the band map and the map show what a
// station brings to the contest, not to the whole log. The logbook works it
// out from the call and the spot. The exchange is only known in the contact.

import type { SpotRow } from "./bus.ts"

/** What the logbook says of one spot. */
export type SpotStanding = { dupe: boolean; /** The band and mode count. */ counts: boolean; needs: string[] }

/** What the logbook is asked. */
export type SpotAsked = { call: string; freqHz: number; mode: string; state: string | null; homeState: string | null }

export const askedOf = (s: SpotRow): SpotAsked => ({ call: s.call, freqHz: s.freqHz, mode: s.mode, state: s.state ?? null, homeState: s.homeState ?? null })

/** A small move on the same band asks nothing new, so the band takes the place of the frequency. */
export const slotKey = (s: Pick<SpotRow, "call" | "band" | "mode">) => `${s.call} ${s.band} ${s.mode}`

/** The spots as the contest sees them. One that was not looked at yet needs nothing, so nothing flashes up wrongly. */
export function inContest(spots: SpotRow[], standings: ReadonlyMap<string, SpotStanding>): SpotRow[] {
  return spots.map((s) => {
    const known = standings.get(slotKey(s))
    return { ...s, dupe: known?.dupe ?? s.dupe, needs: known?.needs ?? [] }
  })
}
