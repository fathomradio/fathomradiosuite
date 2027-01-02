// Which band to try for a place, in words. What it says is what happened
// before, never a forecast.

import type { BandChance, ChancesView, Days } from "./api.ts"

export const percent = (d: Days | undefined) => (d && d.active ? Math.round((100 * d.worked) / d.active) : null)

const agoText = (min: number) => (min < 60 ? `${min} min ago` : `${Math.round(min / 60)} h ago`)
const stations = (n: number) => `${n} ${n === 1 ? "station" : "stations"}`

/** The reasons for a band at this hour, the strongest first. */
export function whyBand(b: BandChance, hour: number): string[] {
  const why: string[] = []
  if (b.heardMeMin !== null) why.push(`${stations(b.heardMe)} there reported hearing you, the last ${agoText(b.heardMeMin)}`)
  if (b.heardHereMin !== null) why.push(`Your receivers heard ${stations(b.heardHere)} there, the last ${agoText(b.heardHereMin)}`)
  const now = b.hours[hour]
  if (now?.worked) why.push(`Worked on ${now.worked} of the ${now.active} days you were on ${b.band} around this hour`)
  else if (now?.active) why.push(`Never worked on the ${now.active} ${now.active === 1 ? "day" : "days"} you were on ${b.band} around this hour`)
  else why.push(`You were never on ${b.band} around this hour`)
  return why
}

/** The bands with a reason to try them now: heard within the hour, or worked at this hour before. */
export const toTry = (v: ChancesView) => v.bands.filter((b) => (b.heardMeMin ?? 99) <= 60 || (b.heardHereMin ?? 99) <= 60 || (b.hours[v.hour]?.worked ?? 0) > 0)

export const cellText = (band: string, hour: number, d: Days) =>
  `${band}, ${String(hour).padStart(2, "0")} UTC: ${d.active ? `worked on ${d.worked} of ${d.active} days` : "never on the band"}`

export function basisText(v: ChancesView): string {
  const parts = [`${v.counted} contacts counted, ${v.there} of them with ${v.place}`]
  if (v.away) parts.push(`${v.away} left out because they were made far from your grid`)
  if (v.unplaced) parts.push(`${v.unplaced} do not say where the other station was`)
  return `${parts.join(". ")}.`
}
