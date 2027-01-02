import type { ChaseLine, ChaseRow } from "./api.ts"

/** When the last file ended, in milliseconds. The next one starts there. */
export const LAST_KEY = "fathomlogger.chaser.last"

/** Milliseconds for the start of a local day, `days` later. */
export function localDay(date: string, days = 0): number | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date)
  if (!m) return null
  const [y, mo, d] = [Number(m[1]), Number(m[2]) - 1, Number(m[3])]
  const plain = new Date(y, mo, d)
  if (plain.getMonth() !== mo || plain.getDate() !== d) return null
  // Through the calendar, so a day with a clock change is still one day.
  return new Date(y, mo, d + days).getTime()
}

/**
 * The time to list, end not included. `from` empty means since `last`, or
 * everything. It never reaches past `now`, so the next file misses nothing
 * logged later on the last day.
 */
export function chaseRange(from: string, to: string, last: number | null, now: number): { from: number; to: number } | string {
  const start = from ? localDay(from) : (last ?? 0)
  const end = to ? localDay(to, 1) : now
  if (start === null || end === null) return "Give the dates as year, month and day"
  const until = Math.min(end, now)
  return start < until ? { from: start, to: until } : "The first day is after the last"
}

export type Draft = ChaseLine & { keep: boolean }

/** Every contact chosen, as logged. */
export const drafts = (rows: ChaseRow[]): Draft[] => rows.map((r) => ({ id: r.row.id, summit: r.summit, own: r.own, note: r.note, keep: true }))

export const chosen = (lines: Draft[]): ChaseLine[] => lines.filter((l) => l.keep).map(({ id, summit, own, note }) => ({ id, summit, own, note }))
