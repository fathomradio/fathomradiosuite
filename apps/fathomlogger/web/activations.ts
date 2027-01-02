// Parks and summits in the spot list.

import type { PlannedPark } from "./api.ts"

export type Activation = {
  program: "POTA" | "SOTA" | "WWFF"
  /** Null when the spot named only the program. */
  reference: string | null
  /** From the operator's own park or summit list. */
  name: string | null
  /** Where the lists place it. The station did not say this itself. */
  grid?: string | null
  status: "new" | "before" | "elsewhere" | "today" | "unknown"
}

/** Whose reference it is: `W1/XX-001`, `KFF-9998` or `US-9998`. */
export const programOf = (reference: string): Activation["program"] =>
  reference.includes("/") ? "SOTA" : /^[A-Z0-9]{1,4}FF-\d{4}\b/i.test(reference.trim()) ? "WWFF" : "POTA"

/** What the log says about it. A new one is already marked under Needed. */
export function activationNote(a: Activation): string {
  switch (a.status) {
    case "unknown": return "no reference given"
    case "new": return ""
    case "before": return "worked before today"
    case "elsewhere": return "worked today, counts again here"
    case "today": return "worked today"
  }
}

/** Two activators can work each other: this station is at a park or summit too. */
export function bothActive(activations: Activation[], myRef: string): string | null {
  const mine = myRef.trim()
  if (!mine) return null
  const program = programOf(mine)
  if (!activations.some((a) => a.program === program)) return null
  return { SOTA: "summit to summit", WWFF: "WWFF to WWFF", POTA: "park to park" }[program]
}

/** The reference a draft starts with. An entry holds parks, one summit or WWFF areas, not two of these. */
export function draftRef(activations: Activation[]): string {
  const known = (program: string) => activations.flatMap((a) => (a.program === program && a.reference ? [a.reference] : []))
  const parks = known("POTA")
  return parks.length ? parks.join(",") : known("SOTA")[0] ?? known("WWFF").join(",")
}

export const SHOW = { all: "All spots", needed: "Needed or watched", activations: "Parks and summits" } as const
export type Show = keyof typeof SHOW

export function shows(show: Show, spot: { needs: string[]; watched: string[]; activations: Activation[] }): boolean {
  if (show === "needed") return spot.needs.length > 0 || spot.watched.length > 0
  return show === "all" || spot.activations.length > 0
}

/** The parks a station announced for now. It has not said it is there. */
export const plannedNow = (planned: PlannedPark[], call: string, now: number): PlannedPark[] =>
  planned.filter((p) => p.call === call && p.startMs <= now && now < p.endMs)

/** `now until 18:00`, `today 18:00 to 21:00`, `2026-12-25 14:00 to 17:00`. */
export function planTime(p: Pick<PlannedPark, "startMs" | "endMs">, now: number): string {
  const day = (ms: number) => new Date(ms).toISOString().slice(0, 10)
  const clock = (ms: number) => new Date(ms).toISOString().slice(11, 16)
  const named = (ms: number, beside: number) => (day(ms) === day(beside) ? clock(ms) : `${day(ms)} ${clock(ms)}`)
  if (p.startMs <= now) return `now until ${named(p.endMs, now)}`
  return `${day(p.startMs) === day(now) ? "today" : day(p.startMs)} ${clock(p.startMs)} to ${named(p.endMs, p.startMs)}`
}

/** The grid of a listed park or summit the station says it is at, for one that gave none. */
export const placeGrid = (s: { grid?: string | null; activations: Activation[] }): string | null =>
  s.grid ? null : s.activations.find((a) => a.grid)?.grid ?? null

/** A spot the operator may send for a park just worked. Nothing is sent until they press it. */
export type ParkSpot = { call: string; hz: number; reference: string; note: string; key: string; untilMs: number }

/** The offer lasts this long, as the station may move or stop. */
const PARK_SPOT_MS = 10 * 60_000

/** What to offer for a contact logged now, or null when it has no park. */
export function parkSpotFor(row: { call: string; theirRef: string; mode: string }, hz: number, now: number): ParkSpot | null {
  const reference = row.theirRef.split(",")[0]!.trim().toUpperCase()
  if (!/^[A-Z0-9]{1,6}-\d{4,5}$/.test(reference)) return null
  const day = new Date(now).toISOString().slice(0, 10)
  return {
    call: row.call, hz, reference, note: `${row.mode} ${programOf(reference)} ${reference}`.slice(0, 30),
    key: `${row.call} ${reference} ${Math.floor(hz / 1_000_000)} ${day}`, untilMs: now + PARK_SPOT_MS,
  }
}
