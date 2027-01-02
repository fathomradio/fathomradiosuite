// One choice of band, mode and age for everything on the map.

import { BANDS } from "./bandmap.ts"
import { modeGroup, type ModeGroup } from "./bus.ts"

export const GROUPS: readonly ModeGroup[] = ["CW", "Phone", "Digital"]
/** How old a contact of the log may be, in days. 0 is any. */
export const AGES: Record<number, string> = { 0: "All contacts", 1: "Last 24 hours", 7: "Last 7 days", 30: "Last 30 days", 365: "Last year" }
/** `band` is one, `radio` for that of the radio, or empty for all. No mode is every mode. */
export type MapFilter = { band: string; modes: ModeGroup[]; days: number }
export const EVERYTHING: MapFilter = { band: "", modes: [], days: 0 }

const KEY = "fathomlogger.map.filter"
export function readFilter(store: Pick<Storage, "getItem"> = localStorage): MapFilter {
  try {
    const v = JSON.parse(store.getItem(KEY) ?? "null") as Partial<Record<keyof MapFilter, unknown>> | null
    const modes = Array.isArray(v?.modes) ? GROUPS.filter((g) => (v.modes as unknown[]).includes(g)) : []
    return {
      band: v?.band === "radio" || (typeof v?.band === "string" && Object.hasOwn(BANDS, v.band)) ? v.band : "",
      modes: modes.length === GROUPS.length ? [] : modes,
      days: typeof v?.days === "number" && v.days in AGES ? v.days : 0,
    }
  } catch {
    return EVERYTHING
  }
}
export const saveFilter = (filter: MapFilter, store: Pick<Storage, "setItem"> = localStorage) => store.setItem(KEY, JSON.stringify(filter))

/** The filter with `mode` turned on or off. All of them is the same as none. */
export function withMode(filter: MapFilter, mode: ModeGroup): MapFilter {
  const modes = GROUPS.filter((g) => (g === mode) !== filter.modes.includes(g))
  return { ...filter, modes: modes.length === GROUPS.length ? [] : modes }
}

/** The band to show, with the radio's put in. Empty when that is not known. */
export const bandShown = (filter: MapFilter, radio: string | null) => (filter.band === "radio" ? radio ?? "" : filter.band)

/** Whether something on `band` in `mode` is shown. What is not known is hidden by a choice. */
export const passes = (modes: readonly ModeGroup[], band: string, of: { band: string | null; mode: string }) =>
  (!band || of.band === band) && (!modes.length || modes.includes(modeGroup(of.mode) as ModeGroup))

/** Whether a contact is as young as was asked. */
export const youngEnough = (days: number, row: { date: string; time: string }, now: number) =>
  !days || now - Date.parse(`${row.date}T${row.time.slice(0, 2)}:${row.time.slice(2, 4)}:00Z`) <= days * 86_400_000

/** What is chosen, such as `Only 20M, CW and Digital`, or nothing. */
export function filterText(filter: MapFilter, radio: string | null): string {
  const only = [bandShown(filter, radio), filter.modes.join(" and "), filter.days ? `contacts of the ${AGES[filter.days]!.toLowerCase()}` : ""].filter(Boolean).join(", ")
  const lost = filter.band === "radio" && !radio ? "The radio's band is not known, so every band is shown" : ""
  return [lost, only && `Only ${only}`].filter(Boolean).join(". ")
}
