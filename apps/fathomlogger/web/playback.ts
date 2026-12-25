// Playing back the heard stations of one day. It shows what was there. Nothing
// in it tunes, drafts or logs.

import type { Stay } from "./api.ts"
import { bandCounts, type BandCount } from "./activitybars.ts"

export const DAY_MS = 86_400_000
const MIN = 60_000
/** A station stays in view this long after its last report, as in the spot list. */
export const SHOWN_MS = 15 * MIN
/** How long heard stations are kept. */
const KEPT_DAYS = 90
/** Minutes of the day that pass in a second. */
export const PACES = [5, 15, 60] as const
export type Pace = (typeof PACES)[number]

export const dayStart = (date: string): number => Date.parse(`${date}T00:00:00Z`)
export const dayName = (ms: number): string => new Date(ms).toISOString().slice(0, 10)
export const oldestDay = (now: number): string => dayName(now - KEPT_DAYS * DAY_MS)

/** The stations that were there at `at`, the last reported first. */
export function presentAt(stays: readonly Stay[], at: number, band = ""): Stay[] {
  return stays
    .filter((s) => s.firstMs <= at && s.lastMs + SHOWN_MS > at && (!band || s.band === band))
    .sort((a, b) => Math.min(b.lastMs, at) - Math.min(a.lastMs, at) || b.firstMs - a.firstMs || a.call.localeCompare(b.call))
}

export const countsAt = (stays: readonly Stay[], at: number): BandCount[] =>
  bandCounts(presentAt(stays, at).map((s) => ({ band: s.band, call: s.call, sources: [s.source] })))

/** The next time after `at` when a station came, or null. */
export function nextNews(stays: readonly Stay[], at: number): number | null {
  let next: number | null = null
  for (const s of stays) if (s.firstMs > at && (next === null || s.firstMs < next)) next = s.firstMs
  return next
}

/** `at` one tick later. Where nobody was there, it goes on to the next station. */
export function stepped(stays: readonly Stay[], at: number, byMs: number, end: number): number {
  const next = at + byMs
  if (presentAt(stays, next).length > 0) return Math.min(next, end)
  const news = nextNews(stays, at)
  return news === null ? end : Math.min(Math.max(next, news), end)
}
