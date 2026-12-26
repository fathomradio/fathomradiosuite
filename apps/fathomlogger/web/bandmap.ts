// The band map: spots at their place on one band. This is the arithmetic. BandMap.tsx draws it.

import type { SpotRow } from "./bus.ts"

/** Band edges in hertz, as `Band` in fathomlogger-core has them. */
export const BANDS: Record<string, readonly [number, number]> = {
  "160M": [1_800_000, 2_000_000],
  "80M": [3_500_000, 4_000_000],
  "60M": [5_330_000, 5_407_000],
  "40M": [7_000_000, 7_300_000],
  "30M": [10_100_000, 10_150_000],
  "20M": [14_000_000, 14_350_000],
  "17M": [18_068_000, 18_168_000],
  "15M": [21_000_000, 21_450_000],
  "12M": [24_890_000, 24_990_000],
  "10M": [28_000_000, 29_700_000],
  "6M": [50_000_000, 54_000_000],
  "4M": [70_000_000, 71_000_000],
  "2M": [144_000_000, 148_000_000],
  "1.25M": [220_000_000, 225_000_000],
  "70CM": [420_000_000, 450_000_000],
  "33CM": [902_000_000, 928_000_000],
  "23CM": [1_240_000_000, 1_300_000_000],
  "13CM": [2_300_000_000, 2_450_000_000],
  "9CM": [3_300_000_000, 3_500_000_000],
  "6CM": [5_650_000_000, 5_925_000_000],
  "3CM": [10_000_000_000, 10_500_000_000],
  "1.25CM": [24_000_000_000, 24_250_000_000],
  "6MM": [47_000_000_000, 47_200_000_000],
  "4MM": [75_500_000_000, 81_000_000_000],
  "2.5MM": [119_980_000_000, 123_000_000_000],
  "2MM": [134_000_000_000, 149_000_000_000],
  "1MM": [241_000_000_000, 250_000_000_000],
}

export const LABEL_PX = 20

export function bandOf(freqHz: number | null | undefined): string | null {
  if (!freqHz) return null
  return Object.keys(BANDS).find((band) => freqHz >= BANDS[band][0] && freqHz <= BANDS[band][1]) ?? null
}

/** The spots on `band`, low to high, which is the order they are drawn and stepped through in. */
export function onBand<T extends SpotRow>(spots: T[], band: string): T[] {
  return spots.filter((s) => s.band === band).sort((a, b) => a.freqHz - b.freqHz || b.heardMs - a.heardMs)
}

/** Tall enough for `zoom` and for every label. */
export function mapHeight(zoom: number, count: number): number {
  return Math.max(480 * zoom, (count + 1) * LABEL_PX)
}

/** Pixels from the top for a frequency, with half a label kept free at both ends. */
export function placeHz(freqHz: number, band: string, height: number): number {
  const [low, high] = BANDS[band]
  return LABEL_PX / 2 + ((freqHz - low) / (high - low)) * (height - LABEL_PX)
}

/**
 * Label centres for sorted places, none covering another. Labels that would
 * touch become a group centred on its own places. The line drawn to the scale
 * keeps the frequency honest.
 */
export function placeLabels(places: number[], height: number): number[] {
  const groups: { sum: number; count: number; top: number }[] = []
  for (const place of places) {
    let group = { sum: place, count: 1, top: place }
    for (;;) {
      const room = height - LABEL_PX / 2 - (group.count - 1) * LABEL_PX
      const centred = group.sum / group.count - ((group.count - 1) * LABEL_PX) / 2
      group.top = Math.max(LABEL_PX / 2, Math.min(room, centred))
      const above = groups.at(-1)
      if (!above || above.top + above.count * LABEL_PX <= group.top) break
      groups.pop()
      group = { sum: above.sum + group.sum, count: above.count + group.count, top: 0 }
    }
    groups.push(group)
  }
  return groups.flatMap(({ top, count }) => Array.from({ length: count }, (_, i) => top + i * LABEL_PX))
}

/** Round frequencies to mark on the scale, no closer than two labels. */
export function ticks(band: string, height: number): number[] {
  const [low, high] = BANDS[band]
  const smallest = ((high - low) / height) * LABEL_PX * 2
  let step = 1_000
  for (let i = 0; step < smallest; i++) step *= i % 3 === 1 ? 2.5 : 2
  const out = []
  for (let hz = Math.ceil(low / step) * step; hz <= high; hz += step) out.push(hz)
  return out
}
