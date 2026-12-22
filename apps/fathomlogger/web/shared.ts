// Words for the Shared log dialog. The logbook finds the conflicts and keeps
// every version; nothing here picks a side.

import type { ConflictSide, SharedLog } from "./api.ts"

const counted = (n: number, one: string) => `${n} ${n === 1 ? one : `${one}s`}`

/** What the key covers in this log. A key that covers nothing must not read as "no conflicts". */
export function sharedLine(log: SharedLog): string {
  if (!log.shared) return "This log shares no contacts under this key. Check that it is this activation's key."
  const shared = `${counted(log.shared, "contact")} shared`
  return log.conflicts.length ? `${shared}, ${counted(log.conflicts.length, "conflict")} to settle` : `${shared}, no conflicts`
}

/** Heading of a side: where the version is, and whether it deletes the contact. */
export function sideTitle(side: ConflictSide): string {
  return `${side.shown ? "This log" : "Another computer"}${side.deleted ? " (deleted)" : ""}`
}

/** What a choice did. */
export function settledNote(side: ConflictSide): string {
  const done = side.deleted ? `Kept ${side.row.call} deleted` : `Kept the version of ${side.row.call} from ${side.shown ? "this log" : "the other computer"}`
  return `${done}. The other computers take it at their next exchange.`
}
