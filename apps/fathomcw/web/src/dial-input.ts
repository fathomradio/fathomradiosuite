/**
 * The dial box as typed: "7030.5", "7030,5", "14.025" (MHz), "7025".
 * `null` while the text is not a frequency yet ("", "7030.", "-").
 * No amateur band is below 100 kHz, so a smaller number is MHz.
 */
export function parseDialKhz(text: string): number | null {
  const clean = text.trim().replace(",", ".")
  if (!/^\d+(\.\d+)?$/.test(clean)) return null
  const value = Number(clean)
  if (!(value > 0)) return null
  const khz = value < 100 ? value * 1000 : value
  return Number(khz.toFixed(3))
}

/** Place values of the digit readout, from 1 GHz down to 1 Hz. Digits above 1 MHz show only once one is non-zero. */
export const DIGIT_PLACES = [1e9, 1e8, 1e7, 1e6, 1e5, 1e4, 1e3, 100, 10, 1]

/** Digits of a frequency in Hz, most significant first, with leading zeros dropped above MHz. */
export function dialDigits(hz: number): { place: number; digit: number; lead: boolean }[] {
  const value = Math.max(0, Math.round(hz))
  const out: { place: number; digit: number; lead: boolean }[] = []
  let seen = false
  for (const place of DIGIT_PLACES) {
    const digit = Math.floor(value / place) % 10
    if (digit) seen = true
    // Always show from the 1 MHz digit down.
    const lead = !seen && place > 1e6
    out.push({ place, digit, lead })
  }
  return out.filter((d) => !d.lead)
}

/** Step one digit up or down. Carries into the digits above, never below 0. */
export function stepDigit(hz: number, place: number, direction: number) {
  return Math.max(0, Math.round(hz) + place * Math.sign(direction))
}

/** Set one digit to `digit`, keeping the others. */
export function setDigit(hz: number, place: number, digit: number) {
  const value = Math.max(0, Math.round(hz))
  const current = Math.floor(value / place) % 10
  return value + (Math.max(0, Math.min(9, Math.round(digit))) - current) * place
}
