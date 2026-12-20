// The contest the entry line is logging into, kept by the page between runs.
// The logbook scores it; this file only stores the setup and words the readouts.

import type { ContestCheck, ContestSetup, ContestView, Multiplier } from "./api.ts"

export const CONTEST_KEY = "fathomlogger.contest"

export const MULTIPLIERS: readonly (readonly [Multiplier, string])[] = [
  ["none", "None"],
  ["dxcc", "DXCC entity"],
  ["state", "US state"],
  ["grid", "Grid square"],
]

type Store = Pick<Storage, "getItem" | "setItem" | "removeItem">

/** The saved setup, or null when no contest is running or the saved text is unreadable. */
export function readContest(store: Store): ContestSetup | null {
  try {
    const saved = JSON.parse(store.getItem(CONTEST_KEY) ?? "null") as Partial<ContestSetup> | null
    if (!saved || typeof saved.id !== "string" || !saved.id.trim()) return null
    const multiplier = MULTIPLIERS.some(([m]) => m === saved.multiplier) ? saved.multiplier! : "none"
    const points = Number.isInteger(saved.points) && saved.points! >= 0 ? saved.points! : 1
    return { id: saved.id, points, multiplier, since: typeof saved.since === "string" ? saved.since : null }
  } catch {
    return null
  }
}

/** Save `setup`, or forget the contest with null. */
export function saveContest(store: Store, setup: ContestSetup | null): void {
  if (setup) store.setItem(CONTEST_KEY, JSON.stringify(setup))
  else store.removeItem(CONTEST_KEY)
}

/**
 * The setup the form describes, or the reason it cannot start. The id is
 * the ADIF `CONTEST_ID`, upper case; points are whole and not negative.
 */
export function setupFrom(form: {
  id: string
  points: string
  multiplier: Multiplier
  since: string
}): ContestSetup | string {
  const id = form.id.trim().toUpperCase()
  if (!id) return "Name the contest, such as ARRL-SS-CW"
  if (/\s/.test(id)) return "Use a contest id without spaces, such as ARRL-SS-CW"
  const points = Number(form.points.trim())
  if (!form.points.trim() || !Number.isInteger(points) || points < 0) return `Points per contact must be a whole number, not ${form.points}`
  const since = form.since.trim()
  if (since && !/^\d{4}-?\d{2}-?\d{2}$/.test(since)) return `${since} is not a date (YYYY-MM-DD)`
  return { id, points, multiplier: form.multiplier, since: since || null }
}

/** `TEST-SPRINT · 12 contacts · 24 pts × 8 = 192`. */
export function scoreLine(id: string, v: ContestView, multiplier: Multiplier): string {
  const contacts = `${v.qsos} contact${v.qsos === 1 ? "" : "s"}`
  const dupes = v.dupes ? ` (+${v.dupes} dupe${v.dupes === 1 ? "" : "s"})` : ""
  const score = multiplier === "none" ? `${v.total} pts` : `${v.points} pts × ${v.multipliers} = ${v.total}`
  return `${id} · ${contacts}${dupes} · ${score}`
}

/** What logging the line would add, before Enter: `+2 pts, new multiplier`. */
export function checkNote(c: ContestCheck): string {
  return `+${c.points} pt${c.points === 1 ? "" : "s"}${c.newMultiplier ? ", new multiplier" : ""}`
}
