// Calls the operator wants to hear about: a needed DXCC, a friend, a club.
// Patterns are callsigns with `*` (any run) and `?` (one character), so
// `VP8*`, `*/MM` and `K1A?C` all work. A bare prefix with no wildcard only
// matches the whole call; write `JA*` for every JA.

export type WatchRule = { text: string; test: RegExp }

/** Split on commas, spaces, or new lines. `#` starts a comment to the end of the line. */
export function parseWatchList(text: string): WatchRule[] {
  const rules: WatchRule[] = []
  const seen = new Set<string>()
  for (const line of text.split(/\r?\n/)) {
    const body = line.split("#")[0]
    for (const raw of body.split(/[\s,;]+/)) {
      const word = raw.trim().toUpperCase()
      if (!word || !/^[A-Z0-9/*?]+$/.test(word) || seen.has(word)) continue
      seen.add(word)
      const source = word.replace(/[.+^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*").replace(/\?/g, ".")
      rules.push({ text: word, test: new RegExp(`^${source}$`) })
    }
  }
  return rules
}

export function watched(call: string, rules: WatchRule[]): WatchRule | null {
  const upper = call.trim().toUpperCase()
  if (!upper) return null
  return rules.find((rule) => rule.test.test(upper)) ?? null
}

/** How long one call on one frequency stays quiet after an alert. */
export const ALERT_QUIET_MS = 10 * 60_000

export type AlertMemory = Map<string, number>

type Heard = { callsign: string; frequencyKhz: number; confirmed?: boolean }

/**
 * Confirmed spots that match the watch list and were not announced in the last
 * ten minutes on (about) the same frequency. Records the ones it returns.
 */
export function newAlerts<T extends Heard>(spots: T[], rules: WatchRule[], memory: AlertMemory, now: number): T[] {
  if (rules.length === 0) return []
  for (const [key, at] of memory) if (now - at > ALERT_QUIET_MS) memory.delete(key)
  const out: T[] = []
  for (const spot of spots) {
    if (!spot.confirmed || !watched(spot.callsign, rules)) continue
    const key = `${spot.callsign.toUpperCase()}|${Math.round(spot.frequencyKhz)}`
    if (memory.has(key)) continue
    memory.set(key, now)
    out.push(spot)
  }
  return out
}
