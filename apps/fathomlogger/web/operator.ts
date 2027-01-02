// Handing the seat to another operator without losing or miscrediting a
// half-typed contact. A parked draft keeps the operator who started it.

import { formatFrequency, type EntryFields } from "./entry.ts"

const PARKED_KEY = "fathomlogger.parked"
const MOST_PARKED = 20

/** How much one operator has logged under the current station call. */
export type OperatorTotal = { call: string | null; today: number; total: number }

/** `line.operator` holds who started it; empty means the station call itself. */
export type ParkedDraft = { id: string; line: EntryFields & { operator: string }; parkedMs: number }

/** Park the line under the operator it belongs to. */
export function park(line: EntryFields, operator: string | null | undefined, id: string, now: number): ParkedDraft {
  return { id, line: { ...line, operator: line.operator ?? operator ?? "" }, parkedMs: now }
}

export function readParked(storage: Pick<Storage, "getItem">): ParkedDraft[] {
  try {
    const saved: unknown = JSON.parse(storage.getItem(PARKED_KEY) ?? "[]")
    if (!Array.isArray(saved)) return []
    return saved.filter(
      (d): d is ParkedDraft =>
        typeof d?.id === "string" && typeof d.parkedMs === "number" && typeof d.line?.call === "string" && typeof d.line.operator === "string",
    )
  } catch {
    return []
  }
}

export function saveParked(storage: Pick<Storage, "setItem">, parked: ParkedDraft[]) {
  storage.setItem(PARKED_KEY, JSON.stringify(parked))
}

/** Add a draft, or say why not. Nothing is dropped to make room. */
export function addParked(parked: ParkedDraft[], draft: ParkedDraft): ParkedDraft[] | null {
  return parked.length < MOST_PARKED ? [...parked, draft] : null
}

/** Who a contact is credited to, in words. */
export function operatorName(call: string | null | undefined): string {
  return call || "the station call"
}

/** `K1ABC at R01, typed by K1ABD`, for the button and the shift list. */
export function seatLabel(operator: string, seat: { position: string | null; helper: string | null }): string {
  return `${operator}${seat.position ? ` at ${seat.position}` : ""}${seat.helper ? `, typed by ${seat.helper}` : ""}`
}

/** `1944 to 2010 UTC`, with the day when it is not today's. */
export function shiftTimes(startMs: number, endMs: number | null, now: number): string {
  const at = (ms: number) => {
    const iso = new Date(ms).toISOString()
    const time = iso.slice(11, 13) + iso.slice(14, 16)
    return iso.slice(0, 10) === new Date(now).toISOString().slice(0, 10) ? time : `${iso.slice(0, 10)} ${time}`
  }
  return endMs === null ? `since ${at(startMs)} UTC` : `${at(startMs)} to ${at(endMs)} UTC`
}

/** `K1AMXT on 14.025 CW, by K1ABC`. */
export function parkedLabel({ line }: ParkedDraft): string {
  return `${line.call.trim() || "No call yet"} on ${formatFrequency(line.freqHz) || "no frequency"} ${line.mode}, by ${operatorName(line.operator)}`
}
