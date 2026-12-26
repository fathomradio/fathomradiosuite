// The comparison of two antennas in words.

import type { AntennasView, Compared } from "./api.ts"

/** With fewer stations than this, chance decides. A rule of thumb. */
export const FEW_STATIONS = 5

const db = (n: number) => `${Math.abs(n).toFixed(1).replace(/\.0$/, "")} dB`

/** What a row says, for a person. The middle half on both sides of zero says nothing. */
export function verdict(row: Compared, first: string, second: string): string {
  if (row.stations < FEW_STATIONS) return `Too few stations to tell: ${row.stations} of at least ${FEW_STATIONS}`
  if (row.low <= 0 && row.high >= 0) return "No clear difference"
  return `${row.median > 0 ? first : second} is stronger by about ${db(row.median)}`
}

/** `+3 dB` for the first antenna, `-3 dB` for the second. */
export const signed = (n: number) => `${n > 0 ? "+" : n < 0 ? "−" : ""}${db(n)}`

/** The two to compare: what was chosen while it is known, then those used last. */
export function theTwo(known: AntennasView["known"], first: string, second: string): [string, string] {
  const names = known.map(([name]) => name)
  const a = names.includes(first) ? first : names.find((n) => n !== second) ?? ""
  const b = names.includes(second) && second !== a ? second : names.find((n) => n !== a) ?? ""
  return [a, b]
}
