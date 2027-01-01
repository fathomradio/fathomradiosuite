// Whether the operator is heard now in the country of a spotted station: by the
// reports of the last hour that the app keeps. Nothing is sent or asked for.

import type { SpotRow } from "./bus.ts"
import type { RosterRow } from "./rules.ts"

/** Stations that heard the operator, by DXCC number and band. */
export type Reach = ReadonlyMap<string, number>
const keyOf = (dxcc: number, band: string) => `${dxcc} ${band.toUpperCase()}`
export const reachOf = (list: readonly [number, string, number][]): Reach => new Map(list.map(([dxcc, band, n]) => [keyOf(dxcc, band), n]))

export const withReach = (rows: readonly RosterRow[], reach: Reach): RosterRow[] =>
  reach.size === 0 ? [...rows] : rows.map((s) => {
    const n = s.dxcc && s.band ? reach.get(keyOf(s.dxcc, s.band)) : undefined
    return n ? { ...s, reach: n } : s
  })

/** The log lacks its entity, ever, on the band or confirmed. A call that may be wrong does not count. */
export const needsEntity = (needs: readonly string[]) => needs.find((need) => /\bentity\b/.test(need) && !need.endsWith(", perhaps"))

export const reachText = (s: Pick<SpotRow, "entity" | "band"> & { reach?: number }) =>
  `${s.reach} ${s.reach === 1 ? "station" : "stations"} in ${s.entity ?? "its country"} heard you on ${s.band} in the last hour`
