import type { AwardSlot } from "./api.ts"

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
