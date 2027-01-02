// Peak SNR of the tuned passband over time, one value per second.
//
// The spectrum worker measures every waterfall line before any display noise
// reduction. Here the lines are folded into one-second peaks, kept for a few
// minutes, with marks the operator drops while switching antennas or
// settings so the two halves can be compared.

export type SnrPoint = { sec: number; db: number }
export type SnrMark = { sec: number; label: string }
export type SnrStats = { now: number | null; peak: number | null; mean: number | null }

export const SNR_SECONDS = 300

export class SnrHistory {
  readonly seconds: number
  points: SnrPoint[] = []
  marks: SnrMark[] = []
  /** Marks dropped since the last clear, so labels never repeat. */
  private dropped = 0
  /** Bumped on every change, so a view knows when to redraw. */
  version = 0

  constructor(seconds = SNR_SECONDS) {
    this.seconds = seconds
  }

  /** Lines measured at `nowMs`. NaN values (no band yet) are skipped. */
  push(values: ArrayLike<number>, nowMs: number) {
    let peak = -Infinity
    for (let i = 0; i < values.length; i += 1) if (values[i] > peak) peak = values[i]
    if (!Number.isFinite(peak)) return
    const sec = Math.floor(nowMs / 1000)
    const last = this.points[this.points.length - 1]
    if (last && last.sec === sec) {
      if (peak <= last.db) return
      last.db = peak
    } else this.points.push({ sec, db: peak })
    this.trim(sec)
    this.version += 1
  }

  /** Drop a mark at `nowMs`, labelled A, B, … Z, then AA, AB, … in turn. */
  mark(nowMs: number): SnrMark {
    const label = markLabel(this.dropped)
    this.dropped += 1
    const mark = { sec: Math.floor(nowMs / 1000), label }
    this.marks.push(mark)
    this.version += 1
    return mark
  }

  clear() {
    this.points = []
    this.marks = []
    this.dropped = 0
    this.version += 1
  }

  /** The newest second, and the peak and mean of everything kept (or since `fromSec`). */
  stats(fromSec = -Infinity, toSec = Infinity): SnrStats {
    const inside = this.points.filter((point) => point.sec >= fromSec && point.sec < toSec)
    if (!inside.length) return { now: null, peak: null, mean: null }
    let peak = -Infinity
    let sum = 0
    for (const point of inside) {
      peak = Math.max(peak, point.db)
      sum += point.db
    }
    return { now: inside[inside.length - 1].db, peak, mean: sum / inside.length }
  }

  /** Mean of each stretch between marks, for an A/B readout. */
  segments(): { label: string; mean: number | null; peak: number | null }[] {
    return this.marks.map((mark, i) => {
      const next = this.marks[i + 1]?.sec ?? Infinity
      const { mean, peak } = this.stats(mark.sec, next)
      return { label: mark.label, mean, peak }
    })
  }

  private trim(nowSec: number) {
    const oldest = nowSec - this.seconds
    let drop = 0
    while (drop < this.points.length && this.points[drop].sec <= oldest) drop += 1
    if (drop) this.points.splice(0, drop)
    // Keep the last mark before the window so the first stretch keeps its label.
    let keep = 0
    while (keep + 1 < this.marks.length && this.marks[keep + 1].sec <= oldest) keep += 1
    if (keep) this.marks.splice(0, keep)
  }
}

/** Label of the mark at `index` (from 0): A … Z, AA … AZ, BA, … */
export function markLabel(index: number): string {
  let n = Math.max(0, Math.floor(index)) + 1
  let label = ""
  while (n > 0) {
    n -= 1
    label = String.fromCharCode(65 + (n % 26)) + label
    n = Math.floor(n / 26)
  }
  return label
}
