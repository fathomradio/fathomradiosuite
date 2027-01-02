// Limits and parsing for typed settings: a field is checked when it loses
// focus, so a half-typed number is never clamped mid-keystroke.

export const RIT_LIMIT_HZ = 9999
export const PITCH_MIN_HZ = 100
export const PITCH_MAX_HZ = 3000
export const TRANSVERTER_MAX_KHZ = 10_000_000
export const DECODE_BAND_MAX_HZ = 96_000
export const COPIES_MAX = 10
export const SPOT_TTL_MAX_MIN = 1440
export const SNR_MAX_DB = 60
export const WPM_MAX = 99

/** A typed RIT offset in Hz, clamped to ±9999. Text that is not a number keeps `fallback`. */
export function clampRit(text: string, fallback: number): number {
  const value = Number.parseInt(text.trim(), 10)
  if (!Number.isFinite(value)) return fallback
  return Math.max(-RIT_LIMIT_HZ, Math.min(RIT_LIMIT_HZ, value))
}

export type NumberCheck = { value: number; note: string }

/**
 * Read a typed number for a field with limits. Text that is not a number keeps
 * `fallback` and says so; a number out of range is clamped and says so.
 */
export function checkNumber(text: string, fallback: number, min: number, max: number, integer = true): NumberCheck {
  const trimmed = text.trim()
  const parsed = integer ? Number.parseInt(trimmed, 10) : Number.parseFloat(trimmed)
  if (trimmed === "" || !Number.isFinite(parsed) || !/^[-+]?\d*\.?\d*$/.test(trimmed)) {
    return { value: fallback, note: `Enter a number from ${min} to ${max}.` }
  }
  if (parsed < min) return { value: min, note: `Set to ${min}, the lowest allowed.` }
  if (parsed > max) return { value: max, note: `Set to ${max}, the highest allowed.` }
  return { value: parsed, note: "" }
}

/** A low–high pair where 0 on either side means "no limit". Returns a note when low is above high. */
export function rangeNote(low: number, high: number, unit: string): string {
  if (low > 0 && high > 0 && low > high) return `The lower limit (${low} ${unit}) is above the upper one (${high} ${unit}), so nothing passes.`
  return ""
}
