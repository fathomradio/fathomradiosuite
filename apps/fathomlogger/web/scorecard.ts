// What the scorecard says about its numbers.

import type { Reach, TallyRow } from "./api.ts"

/** The line with the most contacts. The first wins a tie. */
export function best(rows: readonly TallyRow[]): TallyRow | null {
  return rows.reduce<TallyRow | null>((top, r) => (top && top.contacts >= r.contacts ? top : r), null)
}

/** `K1ABC, 1234 km`, or that both grids are the same. */
export function reachText({ call, km }: Reach): string {
  return `${call}, ${km ? `${km} km` : "same grid"}`
}
