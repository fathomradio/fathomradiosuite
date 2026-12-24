// The page's time: this device's clock, or a time to plan with that stands
// still or runs. No DOM here.

export interface Planned {
  /** Unix seconds it was at `since`. */
  at: number
  /** The device's clock then, in Unix seconds. */
  since: number
  /** 0 stands still. */
  speed: number
}

export const SPEEDS: readonly [number, string][] = [[0, "Standing still"], [1, "Running"], [10, "10 times as fast"], [60, "60 times as fast"]]

/** Years the predictions are asked for at most, so that a slip of a digit is no year 20026. */
const FIRST = Date.UTC(1990, 0, 1) / 1000
const LAST = Date.UTC(2100, 0, 1) / 1000

export const standing = (at: number): Planned => ({ at, since: 0, speed: 0 })
export const plannedNow = (p: Planned, device: number) => (p.speed ? Math.min(LAST, p.at + Math.max(0, device - p.since) * p.speed) : p.at)
export const withSpeed = (p: Planned, speed: number, device: number): Planned => ({ at: plannedNow(p, device), since: device, speed })

/** Where a search for passes starts. While time runs, it moves only now and then. */
export function searchFrom(p: Planned | null, device: number): number {
  if (p && !p.speed) return p.at
  const step = p && p.speed > 1 ? 7200 : 1800
  return Math.floor((p ? plannedNow(p, device) : device) / step) * step
}

/** For an input of date and time, in UTC. */
export const toInput = (utc: number) => new Date(utc * 1000).toISOString().slice(0, 19)
/** Null for what is no time, or one far away. */
export function fromInput(text: string): number | null {
  const utc = Date.parse(`${text}Z`) / 1000
  return utc >= FIRST && utc <= LAST ? Math.floor(utc) : null
}
