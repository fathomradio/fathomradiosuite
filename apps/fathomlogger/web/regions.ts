// States and provinces on the map, colored by an award, and how it is chosen.

import { states, type Region } from "@fathom/map/places"
import type { AwardSlot, AwardSlots, SlotAward } from "./api.ts"
import type { ModeGroup } from "./bus.ts"

export type RegionAward = Extract<SlotAward, "was" | "provinces">
export type RegionChoice = { award: RegionAward | ""; band: string; mode: ModeGroup | "" }

export const REGION_AWARDS: Record<RegionAward, string> = { was: "US states", provinces: "Canadian provinces" }
const MODES: readonly string[] = ["CW", "Phone", "Digital"]
const KEY = "fathomlogger.map.regions"

/** The chosen award, or none when what is stored is not one. */
export function readRegions(store: Pick<Storage, "getItem"> = localStorage): RegionChoice {
  const none: RegionChoice = { award: "", band: "", mode: "" }
  try {
    const { award, band, mode } = JSON.parse(store.getItem(KEY) ?? "") as Record<string, unknown>
    if (typeof award !== "string" || !Object.hasOwn(REGION_AWARDS, award)) return none
    return { award: award as RegionAward, band: typeof band === "string" ? band : "", mode: MODES.includes(mode as string) ? (mode as ModeGroup) : "" }
  } catch {
    return none
  }
}
export const saveRegions = (choice: RegionChoice, store: Pick<Storage, "setItem"> = localStorage) => store.setItem(KEY, JSON.stringify(choice))

export type RegionState = "needed" | "worked" | "confirmed"
export const REGION_STATES: Record<RegionState, string> = { needed: "Needed", worked: "Worked only", confirmed: "Confirmed" }

/** One state and where it stands. `bands` are those it was worked on, with `*` where confirmed. */
export type RegionRow = { region: Region; state: RegionState; bands: string[] }

function stateOf(slot: AwardSlot | undefined, at: number | null, mode: string): RegionState {
  if (!slot) return "needed"
  if (at !== null) {
    const cell = slot.cells[at] ?? null
    return cell === null ? "needed" : cell ? "confirmed" : "worked"
  }
  // Credit a sponsor granted does not say which mode it was for.
  return slot.confirmed || (slot.granted && !mode) ? "confirmed" : slot.worked ? "worked" : "needed"
}

/** The states of an award with their status. One that the award does not count, such as DC for WAS, is left out. */
export function regionRows(choice: RegionChoice, list: AwardSlots | null): RegionRow[] {
  if (!choice.award || !list) return []
  const country = choice.award === "was" ? "US-" : "CA-"
  const at = choice.band ? list.bands.indexOf(choice.band) : null
  const slots = new Map(list.slots.map((s) => [s.key, s]))
  return states().flatMap((region) => {
    if (!region.code.startsWith(country)) return []
    const slot = slots.get(region.code.slice(3))
    if (!slot && list.complete) return []
    return [{ region, state: stateOf(slot, at, choice.mode), bands: slot ? list.bands.flatMap((b, i) => (slot.cells[i] == null ? [] : [slot.cells[i] ? `${b}*` : b])) : [] }]
  })
}

/** What the map says of a state: `Connecticut: worked only (20M, 40M*)`. */
export const regionTitle = ({ region, state, bands }: RegionRow) =>
  `${region.name}: ${REGION_STATES[state].toLowerCase()}${bands.length ? ` (${bands.join(", ")})` : ""}`

/** How many states are in each status. */
export function regionCounts(rows: readonly RegionRow[]): Record<RegionState, number> {
  const counts = { needed: 0, worked: 0, confirmed: 0 }
  for (const { state } of rows) counts[state]++
  return counts
}
