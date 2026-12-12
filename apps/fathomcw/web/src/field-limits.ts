// Limits and parsing for typed settings: a field is checked when it loses
// focus, so a half-typed number is never clamped mid-keystroke.

export const RIT_LIMIT_HZ = 9999

/** A typed RIT offset in Hz, clamped to ±9999. Text that is not a number keeps `fallback`. */
export function clampRit(text: string, fallback: number): number {
  const value = Number.parseInt(text.trim(), 10)
  if (!Number.isFinite(value)) return fallback
  return Math.max(-RIT_LIMIT_HZ, Math.min(RIT_LIMIT_HZ, value))
}
