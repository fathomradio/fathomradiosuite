// Entering a contest without assistance. While it is on, this window shows no
// spots, and the other apps hear it over the station and show none either, nor
// anything they copied from CW. Every change is kept with its time, so the
// operator can say truthfully how the entry was made.

import type { ContestSetup } from "./api.ts"

export const UNASSISTED_KEY = "fathomlogger.unassisted"

/** `contest` tells one running of a contest from the next. */
export type Unassisted = { contest: string; on: boolean; changes: { at: number; on: boolean }[] }

type Store = Pick<Storage, "getItem" | "setItem">

export const contestKey = (setup: ContestSetup | null) => (setup ? `${setup.id} ${setup.since ?? ""}` : "")

/** What was kept for this contest. Another contest starts with assistance. */
export function readUnassisted(store: Store, setup: ContestSetup | null): Unassisted {
  const none: Unassisted = { contest: contestKey(setup), on: false, changes: [] }
  try {
    const kept = JSON.parse(store.getItem(UNASSISTED_KEY) ?? "null") as Partial<Unassisted> | null
    if (!setup || !kept || kept.contest !== none.contest || !Array.isArray(kept.changes)) return none
    const changes = kept.changes.filter((c) => Number.isFinite(c?.at) && typeof c.on === "boolean")
    return { ...none, on: changes.at(-1)?.on ?? false, changes }
  } catch {
    return none
  }
}

export function turnUnassisted(store: Store, was: Unassisted, on: boolean, now: number): Unassisted {
  if (was.on === on) return was
  const next = { ...was, on, changes: [...was.changes, { at: now, on }] }
  store.setItem(UNASSISTED_KEY, JSON.stringify(next))
  return next
}

/** For the Contest dialog, next to the entry's category. */
export function unassistedLine(u: Unassisted): string {
  const time = (at: number) => `${new Date(at).toISOString().slice(0, 16).replace("T", " ")} UTC`
  if (!u.changes.length) return "Unassisted was not switched on in this contest."
  return `${u.changes.map((c) => `${c.on ? "Unassisted" : "Spots shown again"} from ${time(c.at)}`).join(". ")}.`
}
