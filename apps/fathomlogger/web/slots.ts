import type { AwardSlot, SlotAward } from "./api.ts"

export const SLOT_AWARDS: readonly (readonly [SlotAward, string])[] = [
  ["dxcc", "DXCC entities"],
  ["was", "US states"],
  ["waz", "CQ zones"],
  ["ituz", "ITU zones"],
  ["continents", "Continents"],
  ["provinces", "Canadian provinces"],
  ["counties", "US counties"],
  ["prefixes", "Prefixes (WPX)"],
  ["grids", "Grids"],
  ["usgrids", "Grids of the 48 states"],
  ["iota", "Islands (IOTA)"],
  ["parks", "Parks hunted"],
  ["summits", "Summits chased"],
]

/** Whether only what was worked is known, and not what is left. */
export const onlyWorked = (award: SlotAward) => ["prefixes", "grids", "iota", "parks", "summits"].includes(award)

/** What to say about a list that has only what was worked. */
export function partialNote(award: SlotAward): string {
  if (award === "dxcc") return "Load a country file in Settings to see the entities you still need. Without one, this lists only those you have worked."
  if (award === "counties") return "Alaska's counties and the independent cities show once you have worked them. County awards treat both in their own way."
  return "This lists only those you have worked. There is no list of the rest."
}

/** Where a list's values come from. */
export function sourceNote(award: SlotAward): string {
  if (award === "ituz" || award === "continents")
    return "Taken from the contact, or from its call and your country file where the contact has none. That is a guess for a station away from home."
  if (award === "prefixes") return "Taken from the call by the CQ WPX rules."
  if (award === "counties") return "Taken from the county in the contact (CNTY). The list is the Census Bureau's for 2017, not an award's own."
  if (award === "grids") return "Taken from the grid in the contact, by its first four characters."
  if (award === "usgrids") return "The 488 grids ARRL lists for the Fred Fish Memorial Award, which counts 6M. A station across the border in the same grid counts here too."
  if (award === "iota") return "Taken from the island number in the contact (IOTA)."
  if (award === "parks" || award === "summits") return "Taken from the references in the contact. These need no confirmation from the other station."
  if (award === "provinces") return "Taken from the contact, for stations in Canada. Territories are included."
  return "Entities are the current DXCC list in your country file. One you worked that is no longer on it shows by number."
}

export type SlotFilter = "needed" | "unconfirmed" | "all"

export const SLOT_FILTERS: readonly (readonly [SlotFilter, string])[] = [
  ["needed", "Not worked"],
  ["unconfirmed", "Worked, not confirmed"],
  ["all", "Everything"],
]

/** The parts of an award the operator asked to see, in their given order. */
export function slotsShown(slots: AwardSlot[], filter: SlotFilter): AwardSlot[] {
  if (filter === "needed") return slots.filter((s) => !s.worked)
  if (filter === "unconfirmed") return slots.filter((s) => s.worked && !s.confirmed && !s.granted)
  return slots
}

export function slotStatus(slot: AwardSlot): string {
  if (slot.granted) return "Granted"
  if (slot.confirmed) return "Confirmed"
  return slot.worked ? "Worked" : "Needed"
}

/** The rows whose name has `text` in it. */
export function slotsNamed(slots: AwardSlot[], text: string): AwardSlot[] {
  const wanted = text.trim().toLowerCase()
  return wanted ? slots.filter((s) => s.name.toLowerCase().includes(wanted)) : slots
}

/** The log search that lists the contacts of a row, or null where there is none. */
export function slotQuery(award: SlotAward, slot: AwardSlot): string | null {
  if (!slot.worked) return null
  const key = slot.key.replace(/ /g, "_")
  if (award === "dxcc") return `dxcc:${key}`
  if (award === "was") return `state:${key}`
  if (award === "parks") return `park:${key}`
  if (award === "summits") return `summit:${key}`
  if (award === "grids" || award === "usgrids") return `grid:${key}`
  const words = { waz: "cqz", ituz: "ituz", continents: "cont", provinces: "province", counties: "county", prefixes: "prefix", iota: "iota" } as const
  return `${words[award]}:${key}`
}
