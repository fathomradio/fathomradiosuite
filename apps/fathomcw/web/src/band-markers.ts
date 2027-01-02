// The stations FathomLogger lists, over the live waterfall, and how much each
// frequency is in use. The colors and the words come from @fathom/waterfall.
import { readMarkers, type BandMarker, type Occupancy } from "@fathom/waterfall"

import type { ColumnRing } from "./column-ring.ts"
import type { StationMark } from "./stations.ts"

export type { BandMarker }

type Invoke = (command: string, args?: object) => Promise<unknown>

/** The logger's list now. Empty in a browser, without a logger, and in an unassisted entry. */
export async function readBandMarkers(): Promise<BandMarker[]> {
  const invoke = (globalThis as { __TAURI__?: { core?: { invoke?: Invoke } } }).__TAURI__?.core?.invoke
  try {
    return invoke ? readMarkers({ markers: await invoke("band_markers") }) : []
  } catch {
    return []
  }
}

export const sameMarkers = (a: BandMarker[], b: BandMarker[]): boolean => a.length === b.length && JSON.stringify(a) === JSON.stringify(b)

/** Spots are given to 100 Hz, and others hear a station on a slightly other pitch. */
const NEAR_HZ = 200

/** What the logger says about a station that is copied here. */
export function loggerMarkOf(mark: Pick<StationMark, "call" | "rfHz">, markers: BandMarker[]): BandMarker | undefined {
  return mark.call ? markers.find((m) => m.call === mark.call && Math.abs(m.freq_hz - mark.rfHz) <= NEAR_HZ) : undefined
}

/** The logger's stations without those that have a label of their own already. */
export function unheard(markers: BandMarker[], marks: Pick<StationMark, "call" | "rfHz">[]): BandMarker[] {
  return markers.filter((m) => !marks.some((mark) => loggerMarkOf(mark, [m])))
}

type Picture = { bins: number; binHz: number; freqMinHz: number; ring?: ColumnRing | null }

/**
 * Count the lines that were added since `seen` lines had been written. Returns
 * how many are written now. `band` is the part the receiver fills, because
 * beyond its filter everything looks clear.
 */
export function hearBand(use: Occupancy, spec: Picture, rfAt: (offsetHz: number) => number, band: { lowHz: number; highHz: number } | null | undefined, seen: number, now: number): number {
  const ring = spec.ring
  if (!ring || !ring.length) return 0
  const fresh = Math.min(ring.length, seen <= ring.written ? ring.written - seen : ring.written)
  const from = band ? Math.max(0, Math.ceil((band.lowHz - spec.freqMinHz) / spec.binHz)) : 0
  const to = band ? Math.min(spec.bins, Math.floor((band.highHz - spec.freqMinHz) / spec.binHz)) : spec.bins
  if (to - from < 2 || !fresh) return ring.written
  const [a, b] = [rfAt(spec.freqMinHz + from * spec.binHz), rfAt(spec.freqMinHz + to * spec.binHz)]
  if (!(a > 0 && b > 0) || a === b) return ring.written
  const line = new Float32Array(to - from)
  for (let t = ring.length - fresh; t < ring.length; t += 1) {
    const row = ring.row(t)
    const [low, high] = ring.range(t)
    // On the lower sideband a higher tone is a lower frequency.
    for (let i = 0; i < line.length; i += 1) line[i] = low + (row[a < b ? from + i : to - 1 - i] / 255) * (high - low)
    use.add(line, Math.min(a, b), Math.max(a, b), now)
  }
  return ring.written
}
