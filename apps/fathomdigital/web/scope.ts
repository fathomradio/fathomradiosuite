// The scope of the band: what lies where, and what a click would do.

import type { ScopeLine } from "./api.ts"
import { bandOf, BANDS, dialText, PLAN_MODES, type Place, type Plan, type PlanMode, type Region } from "./plan.ts"
import { airText } from "./raster.ts"

export type View = { lowHz: number; highHz: number }

/** Widths to choose from. 0 is all that the stream has. */
export const SPANS_HZ = [0, 500_000, 200_000, 100_000, 50_000, 20_000]

/** What to show of a line: `spanHz` around the dial, or around the middle when the dial is elsewhere. */
export function viewOf({ center_hz, width_hz }: Pick<ScopeLine, "center_hz" | "width_hz">, spanHz: number, dialHz: number | null): View {
  const middle = center_hz ?? 0
  const all = { lowHz: middle - width_hz / 2, highHz: middle + width_hz / 2 }
  if (!spanHz || spanHz >= width_hz) return all
  const around = center_hz !== null && dialHz !== null && dialHz > all.lowHz && dialHz < all.highHz ? dialHz : middle
  // The edges stay inside what is heard.
  const lowHz = Math.min(all.highHz - spanHz, Math.max(all.lowHz, around - spanHz / 2))
  return { lowHz, highHz: lowHz + spanHz }
}

/** The strongest place under each of `width` columns. Nothing outside of what was heard. */
export function scopeColumns(levels: Uint8Array, line: Pick<ScopeLine, "center_hz" | "width_hz">, view: View, width: number): Uint8Array {
  const out = new Uint8Array(width)
  const bin = line.width_hz / levels.length
  const first = (view.lowHz - (line.center_hz ?? 0) + line.width_hz / 2) / bin
  const each = (view.highHz - view.lowHz) / bin / width
  for (let x = 0; x < width; x++) {
    const from = Math.floor(first + x * each)
    const to = Math.max(from + 1, Math.floor(first + (x + 1) * each))
    let top = 0
    for (let n = from; n < to; n++) top = Math.max(top, levels[n] ?? 0)
    out[x] = top
  }
  return out
}

/** The level that half of the places are under: the noise, on most bands. */
export function noiseOf(levels: Uint8Array): number {
  const counts = new Uint32Array(256)
  for (const level of levels) counts[level]!++
  let below = 0
  return counts.findIndex((n) => (below += n) * 2 >= levels.length)
}

/** The parts that are in no amateur band. The bands are those of any region. */
export function outside({ lowHz, highHz }: View): View[] {
  const out: View[] = []
  let from = lowHz
  for (const [, low, high] of BANDS) {
    if (high * 1000 <= from || low * 1000 >= highHz) continue
    if (low * 1000 > from) out.push({ lowHz: from, highHz: low * 1000 })
    from = high * 1000
  }
  if (from < highHz) out.push({ lowHz: from, highHz })
  return out
}

/** Where a mode's stations are, by the list of frequencies. */
export type Mark = View & { place: Place; name: string }

export function marksOf(plan: Plan, region: Region, mode: PlanMode | null, view: View): Mark[] {
  return plan
    .filter((p) => (!mode || p.mode === mode) && (!p.region || !region || p.region === region))
    .map((place) => {
      const fm = place.rig === "FM"
      const lower = place.rig.includes("LSB")
      return { place, name: PLAN_MODES[place.mode], lowHz: place.hz - (fm ? 8000 : lower ? 3000 : 0), highHz: place.hz + (fm ? 8000 : lower ? 0 : 3000) }
    })
    .filter((m) => m.highHz > view.lowHz && m.lowHz < view.highHz)
}

/** Marks at round frequencies, about one for every 90 pixels. */
export function scopeTicks({ lowHz, highHz }: View, width: number): { hz: number; text: string }[] {
  const least = ((highHz - lowHz) / Math.max(1, width)) * 90
  const step = [1, 2, 5].flatMap((n) => [2, 3, 4, 5, 6].map((e) => n * 10 ** e)).sort((a, b) => a - b).find((s) => s >= least) ?? 1e7
  const out = []
  for (let hz = Math.ceil(lowHz / step) * step; hz < highHz; hz += step) out.push({ hz, text: airText(hz, step < 1000 ? 1 : 0) })
  return out
}

/** Where a click would put the dial: a mode's own frequency on its shading, else the one that brings the signal to the chosen place. */
export function clickAt(hz: number, marks: Mark[], side: 1 | -1 | null, placeHz: number): { hz: number; rig: string | null } {
  const at = marks.filter((m) => hz >= m.lowHz && hz <= m.highHz).toSorted((a, b) => Number(b.place.main) - Number(a.place.main) || Math.abs(a.place.hz - hz) - Math.abs(b.place.hz - hz))[0]
  return at ? { hz: at.place.hz, rig: at.place.rig || null } : { hz: Math.round(side ? hz - side * placeHz : hz), rig: null }
}

/** What is under the pointer. */
export function hoverText(hz: number, level: number, marks: Mark[], goes: number | null): string {
  const names = [...new Set(marks.filter((m) => hz >= m.lowHz && hz <= m.highHz).map((m) => m.name))]
  return [`${airText(hz)} kHz`, bandOf(hz) ?? "no amateur band", ...names, `${((level - 255) / 2).toFixed(0)} dB`, goes !== null && `a click tunes to ${dialText(goes)}`].filter(Boolean).join(" · ")
}
