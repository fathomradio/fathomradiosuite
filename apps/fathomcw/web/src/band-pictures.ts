// The small waterfalls of the bands that the listener copies and does not draw
// in full. The listener sends one line for each at every update.

export type BandLine = { index: number; lowHz: number; highHz: number; dbMin: number; dbMax: number; levels: number[] }
export type BandPicture = { lowHz: number; highHz: number; /** Newest last, in decibels. */ lines: Float32Array[]; at: number }

/** Lines kept and drawn, one for each pixel. */
export const PICTURE_LINES = 72
/** A band without a line for this long is not running. */
const OVER_MS = 5_000

const isLine = (v: unknown): v is BandLine => {
  const line = v as BandLine | null
  return !!line && Number.isInteger(line.index) && [line.lowHz, line.highHz, line.dbMin, line.dbMax].every(Number.isFinite) && line.highHz > line.lowHz && Array.isArray(line.levels) && line.levels.length > 0
}

export class BandPictures {
  #bands = new Map<number, BandPicture>()

  add(value: unknown, now: number): void {
    if (!isLine(value)) return
    const { index, lowHz, highHz, dbMin, dbMax, levels } = value
    const old = this.#bands.get(index)
    // After a retune the lines from before would stand at the wrong place.
    const same = old && old.lowHz === lowHz && old.highHz === highHz && old.lines[0]?.length === levels.length
    const lines = same ? old.lines : []
    lines.push(Float32Array.from(levels, (v) => dbMin + (v / 255) * (dbMax - dbMin)))
    if (lines.length > PICTURE_LINES) lines.shift()
    this.#bands.set(index, { lowHz, highHz, lines, at: now })
  }

  get(index: number, now: number): BandPicture | null {
    const band = this.#bands.get(index)
    return band && now - band.at < OVER_MS ? band : null
  }
}

/** The noise of the newest lines, which the colors start from. */
export function noiseOf(lines: Float32Array[]): number {
  const known = lines.slice(-5).flatMap((line) => [...line]).sort((a, b) => a - b)
  return known[Math.floor(known.length / 3)] ?? -120
}

/** The calls of a band, the newest first where two would overlap. `gap` is the room for one, as a share of the width. */
export function callsIn(picture: Pick<BandPicture, "lowHz" | "highHz">, spots: { callsign: string; rfHz?: number; seenAt: number }[], gap: number): { call: string; left: number }[] {
  const placed: { call: string; left: number }[] = []
  for (const spot of [...spots].sort((a, b) => b.seenAt - a.seenAt)) {
    if (!spot.rfHz || spot.rfHz < picture.lowHz || spot.rfHz > picture.highHz) continue
    const left = (spot.rfHz - picture.lowHz) / (picture.highHz - picture.lowHz)
    if (placed.every((p) => p.call !== spot.callsign && Math.abs(p.left - left) >= gap)) placed.push({ call: spot.callsign, left })
  }
  return placed
}
