// What the radio's dial number means on the air. A transverter adds a fixed
// offset (a 2 m transverter on a 28 MHz IF adds 116 MHz). A radio whose
// reference oscillator is off reads every frequency off by the same parts
// per million. Both are applied to the dial read over CAT, and undone when
// Fathom tunes the radio.

export type DialMap = {
  /** Added to the radio's dial, kHz. 0 without a transverter. */
  transverterKhz: number
  /** Reference error. +1 ppm means the radio reads 1 ppm low. */
  ppm: number
}

export const NO_MAP: DialMap = { transverterKhz: 0, ppm: 0 }

const scale = (map: DialMap) => 1 + map.ppm / 1_000_000

/** The frequency on the air, Hz, for what the radio reports. */
export function airHz(radioHz: number, map: DialMap): number {
  return (radioHz + map.transverterKhz * 1000) * scale(map)
}

/** What to tell the radio, Hz, to be at `air` on the air. */
export function radioHz(air: number, map: DialMap): number {
  return air / scale(map) - map.transverterKhz * 1000
}

export function isIdentity(map: DialMap): boolean {
  return map.transverterKhz === 0 && map.ppm === 0
}

/**
 * The ppm that makes a known signal read right: tune a station you know (WWV
 * on 10 MHz, a beacon) and give where Fathom heard it and where it really is.
 */
export function ppmFrom(heardHz: number, trueHz: number, current = 0): number {
  if (!(heardHz > 0) || !(trueHz > 0)) return current
  // heard = raw * (1 + current); want raw * (1 + next) = true.
  const raw = heardHz / (1 + current / 1_000_000)
  return Math.round(((trueHz / raw - 1) * 1_000_000) * 100) / 100
}
