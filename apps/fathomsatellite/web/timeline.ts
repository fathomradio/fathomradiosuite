// Where each pass goes on the day's timeline. No DOM and no clock here.
import type { Pass } from "./passes.ts"

export interface Bar {
  pass: Pass
  /** Row, from 0. Passes that overlap are on different rows. */
  lane: number
  /** Left edge and width as a share of the whole, 0 to 1. */
  left: number
  width: number
  /** Peak elevation as a share of the zenith, 0 to 1. */
  height: number
}

/** Bars for the passes between `start` and `end`, each on the first free row. */
export function timeline(passes: readonly Pass[], start: number, end: number): Bar[] {
  const free: number[] = []
  const share = (t: number) => (Math.min(Math.max(t, start), end) - start) / (end - start)
  return passes
    .filter(p => p.end > start && p.start < end)
    .sort((a, b) => a.start - b.start || a.satellite - b.satellite)
    .map(pass => {
      const at = free.findIndex(t => t <= pass.start)
      const lane = at < 0 ? free.length : at
      free[lane] = pass.end
      const left = share(pass.start)
      return { pass, lane, left, width: share(pass.end) - left, height: Math.max(0, pass.peakElevation) / 90 }
    })
}

/** Full hours divisible by `every` between `start` and `end`, on the clock shown. */
export function hourMarks(start: number, end: number, every: number, local: boolean): { utc: number; hour: number }[] {
  const marks: { utc: number; hour: number }[] = []
  // Some zones are a quarter hour off, so step by quarters.
  for (let utc = Math.ceil(start / 900) * 900; utc < end; utc += 900) {
    const d = new Date(utc * 1000)
    const [hour, minute] = local ? [d.getHours(), d.getMinutes()] : [d.getUTCHours(), d.getUTCMinutes()]
    if (minute === 0 && hour % every === 0) marks.push({ utc, hour })
  }
  return marks
}
