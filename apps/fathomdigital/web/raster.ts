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
