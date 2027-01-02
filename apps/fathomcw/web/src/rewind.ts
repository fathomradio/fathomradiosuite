// Scrolling the live waterfall back. The ring keeps more lines than the picture
// shows, and an anchor says which line is at the top. While it is set the
// picture stands still and new lines are kept as before.
import type { ColumnRing } from "./column-ring.ts"

/** The longest time kept, and the most memory for it. A wide I/Q picture has long lines, so it keeps less time. */
const KEEP_SEC = 10 * 60
const KEEP_BYTES = 64 * 1024 * 1024

export function linesKept(bins: number, rate: number, shown: number): number {
  return Math.max(Math.round(shown), Math.min(KEEP_SEC * Math.max(1, rate), Math.floor(KEEP_BYTES / Math.max(1, bins))))
}

export type Shown = {
  /** Lines in the picture. */
  count: number
  /** Lines between the newest and the top of the picture. 0 is live. */
  back: number
  /** The anchor, moved to where there still are lines. */
  at: number
}

/** The part of the ring to draw. `anchor` is what `written` was when the top line came, or null for live. */
export function shownLines(ring: Pick<ColumnRing, "length" | "written">, lines: number, anchor: number | null): Shown {
  const count = Math.min(ring.length, Math.round(lines))
  // After a new input the count starts again, so an anchor from before means nothing.
  const wanted = anchor === null || anchor > ring.written ? 0 : ring.written - anchor
  const back = Math.min(wanted, ring.length - count)
  return { count, back, at: ring.written - back }
}

/** Move by `lines` (positive: back in time). Null when that is live again. */
export function scrolled(ring: Pick<ColumnRing, "length" | "written">, shown: number, anchor: number | null, lines: number): number | null {
  const now = shownLines(ring, shown, anchor)
  const back = Math.min(ring.length - now.count, Math.max(0, now.back + Math.round(lines)))
  return back === 0 ? null : ring.written - back
}

/** How long ago, such as 0:35 or 4:05. */
export function agoText(ms: number): string {
  const s = Math.max(0, Math.round(ms / 1000))
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`
}
