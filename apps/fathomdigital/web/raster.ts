// Spectrum lines to screen columns.

import type { Line } from "./api.ts"

/** The strongest bin under each of `width` columns that span 0 to `topHz`. */
export function columns(line: Line, topHz: number, width: number): Uint8Array {
  const out = new Uint8Array(width)
  const binsPerColumn = topHz / line.hz_per_bin / width
  for (let x = 0; x < width; x++) {
    const from = Math.floor(x * binsPerColumn)
    const to = Math.max(from + 1, Math.floor((x + 1) * binsPerColumn))
    let top = 0
    for (let bin = from; bin < to; bin++) top = Math.max(top, line.levels[bin] ?? 0)
    out[x] = top
  }
  return out
}

/** Even steps for the scale, about one for every 90 pixels. */
export function ticks(topHz: number, width: number): number[] {
  const step = [100, 200, 500, 1000].find((s) => (s / topHz) * width >= 60) ?? 2000
  return Array.from({ length: Math.ceil(topHz / step) - 1 }, (_, n) => (n + 1) * step)
}

/** Lines on the screen for each line heard, from a slow look back to a fast close look. */
export const SPEEDS = [0.1, 0.25, 0.5, 1, 2, 3, 4]

/**
 * Turns lines heard into lines shown. Below 1, several become one that keeps
 * the strongest of each bin, so a short signal still shows. Above 1, each is
 * shown more than once.
 */
export class Pace {
  private due = 0
  private held: Line | null = null

  /** How often to show the line that comes back, or null when it waits. */
  push(line: Line, speed: number): { line: Line; times: number } | null {
    const held = this.held
    if (held && held.levels.length === line.levels.length && held.hz_per_bin === line.hz_per_bin) {
      line = { ...line, levels: line.levels.map((v, n) => Math.max(v, held.levels[n]!)) }
    }
    // The small part keeps ten tenths from being less than one.
    this.due += speed + 1e-9
    const times = Math.floor(this.due)
    if (!times) {
      this.held = line
      return null
    }
    this.due -= times
    this.held = null
    return { line, times }
  }
}

/** Between the bins when a bin is wider than a column, so a signal has soft edges. */
export function smoothColumns(line: Line, topHz: number, width: number): Uint8Array {
  const binsPerColumn = topHz / line.hz_per_bin / width
  if (binsPerColumn >= 1) return columns(line, topHz, width)
  const out = new Uint8Array(width)
  for (let x = 0; x < width; x++) {
    // A bin's level belongs to its middle.
    const at = Math.max(0, (x + 0.5) * binsPerColumn - 0.5)
    const bin = Math.floor(at)
    const low = line.levels[bin] ?? 0
    out[x] = Math.round(low + (at - bin) * ((line.levels[bin + 1] ?? 0) - low))
  }
  return out
}

/** A line spans this many decibels. */
const SPAN_DB = 60

/** The colors for other limits: `floorDb` above the usual darkest level, and `spanDb` from dark to bright. */
export function limited(words: Uint32Array, floorDb: number, spanDb: number): Uint32Array {
  return words.map((_, level) => {
    const part = ((level / 255) * SPAN_DB - floorDb) / spanDb
    return words[Math.round(255 * Math.min(1, Math.max(0, part)))]!
  })
}

/** Seconds between time lines. 0 is none. */
export const GUIDES_S = [0, 10, 15, 30, 60]

/** Rows, newest first, on which another step of `seconds` began, and its time. Rows without a time have none. */
export function guides(times: (number | null)[], seconds: number): { row: number; text: string }[] {
  if (!seconds) return []
  const step = (at: number) => Math.floor(at / (1000 * seconds))
  return times.flatMap((at, row) => {
    const before = times[row + 1]
    if (at === null || before === null || before === undefined || step(at) <= step(before)) return []
    return [{ row, text: new Date(step(at) * 1000 * seconds).toISOString().slice(11, 19) }]
  })
}
