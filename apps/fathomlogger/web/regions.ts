// Parts of the world on the map, colored by an award, and how it is chosen.

import { directedArea, entityLand } from "@fathom/map/directed"
import { parseLocator } from "@fathom/map/geo"
import { states, type Region } from "@fathom/map/places"
import { boxOutline } from "@fathom/map/projection"
import type { AwardSlot, AwardSlots, SlotAward } from "./api.ts"
import type { ModeGroup } from "./bus.ts"

export type RegionAward = Extract<SlotAward, "was" | "provinces" | "dxcc" | "continents" | "usgrids" | "counties">
export type RegionChoice = { award: RegionAward | ""; band: string; mode: ModeGroup | "" }

export const REGION_AWARDS: Record<RegionAward, string> = { dxcc: "DXCC entities", continents: "Continents", was: "US states", counties: "US counties", usgrids: "Contiguous US grids", provinces: "Canadian provinces" }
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

/** One part and where it stands. It has no rings when the map has no outline of it. `bands` are those it was worked on, with `*` where confirmed. */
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

/** Counties by the key of `countyKey`. They are large, so they come only when asked for. */
export type Counties = { of: (name: string) => Region | undefined }
export async function loadCounties(): Promise<Counties> {
  const { counties, countyKey } = await import("@fathom/map/counties")
  const known = new Map(counties().map((c) => [c.code, c]))
  return { of: (name) => known.get(countyKey(name)) }
}

/** The land of one slot of an award other than states and provinces. */
function landOf(award: RegionAward, slot: AwardSlot, counties: Counties | null): Region {
  if (award === "counties") return counties?.of(slot.key) ?? { code: `${award}-${slot.key}`, name: slot.name, rings: [] }
  if (award === "usgrids") {
    const box = parseLocator(slot.key)?.bounds
    return { code: slot.key, name: slot.key, rings: box ? [boxOutline(box)] : [] }
  }
  // Behind the prefix or the letters of the continent.
  const name = slot.name.replace(/^\S+ /, "")
  const parts = award === "dxcc" ? entityLand(name) : (directedArea(slot.key)?.regions ?? [])
  return { code: `${award}-${slot.key}`, name, rings: parts.flatMap((r) => r.rings) }
}

const bandsOf = (slot: AwardSlot, bands: string[]) => bands.flatMap((b, i) => (slot.cells[i] == null ? [] : [slot.cells[i] ? `${b}*` : b]))

/** The parts of an award with their status. A state that the award does not count, such as DC for WAS, is left out. */
export function regionRows(choice: RegionChoice, list: AwardSlots | null, counties: Counties | null = null): RegionRow[] {
  if (!choice.award || !list || (choice.award === "counties" && !counties)) return []
  const at = choice.band ? list.bands.indexOf(choice.band) : null
  const { award } = choice
  if (award !== "was" && award !== "provinces") {
    return list.slots.map((slot) => ({ region: landOf(award, slot, counties), state: stateOf(slot, at, choice.mode), bands: bandsOf(slot, list.bands) }))
  }
  const country = award === "was" ? "US-" : "CA-"
  const slots = new Map(list.slots.map((s) => [s.key, s]))
  return states().flatMap((region) => {
    if (!region.code.startsWith(country)) return []
    const slot = slots.get(region.code.slice(3))
    if (!slot && list.complete) return []
    return [{ region, state: stateOf(slot, at, choice.mode), bands: slot ? bandsOf(slot, list.bands) : [] }]
  })
}

/** What the map says of a state: `Connecticut: worked only (20M, 40M*)`. */
export const regionTitle = ({ region, state, bands }: RegionRow) =>
  `${region.name}: ${REGION_STATES[state].toLowerCase()}${bands.length ? ` (${bands.join(", ")})` : ""}`

/** How many parts are in each status, also those without an outline. */
export function regionCounts(rows: readonly RegionRow[]): Record<RegionState, number> {
  const counts = { needed: 0, worked: 0, confirmed: 0 }
  for (const { state } of rows) counts[state]++
  return counts
}
