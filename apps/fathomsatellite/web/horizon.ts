// A pass as seen looking out over the horizon. No DOM here.
import type { Pass } from "./passes.ts"

export interface HorizonView {
  /** Compass direction at the left edge, degrees. */
  from: number
  /** How much of the horizon is shown, degrees. */
  width: number
  /** The path as pieces of [degrees from the left edge, elevation]. */
  lines: [number, number][][]
}

const turn = (degrees: number) => ((degrees % 360) + 360) % 360

/**
 * The part of the horizon a pass moves over, with some room at each side. A
 * pass through the zenith can cover all of it.
 */
export function horizonView(sky: Pass["sky"]): HorizonView {
  // Follow the azimuth without the jump at north.
  const azimuths: number[] = []
  for (const [, az] of sky) {
    const last = azimuths.at(-1)
    azimuths.push(last === undefined ? az : last + turn(az - last + 180) - 180)
  }
  const low = Math.min(...azimuths)
  const high = Math.max(...azimuths)
  const width = Math.min(360, Math.max(90, high - low + 30))
  const from = (low + high - width) / 2
  const lines: [number, number][][] = []
  let edge = Number.NaN
  azimuths.forEach((az, i) => {
    // More than once around: the rest comes in again at the other side.
    const lap = Math.floor((az - from) / 360)
    if (lap !== edge) lines.push([])
    edge = lap
    lines.at(-1)!.push([az - from - lap * 360, sky[i]![2]])
  })
  return { from: turn(from), width, lines }
}

/** Where a direction is in the view, or undefined outside it. */
export function across(view: HorizonView, azimuth: number): number | undefined {
  const x = turn(azimuth - view.from)
  return x <= view.width ? x : undefined
}
