import { readSettings, SETTINGS_KEY } from "./ui-settings"
import { readWaterfall, WATERFALL_KEY } from "./waterfall-view"
import { readPrefs, PREFS_KEY, type Prefs } from "./prefs"
import { hasTauri } from "./rig-client"
import { readMonitor, MONITOR_KEY } from "./monitor"

export function savedSettings() {
  try {
    return readSettings(localStorage.getItem(SETTINGS_KEY))
  } catch {
    return readSettings(null)
  }
}

export function savedWaterfall() {
  try {
    return readWaterfall(localStorage.getItem(WATERFALL_KEY))
  } catch {
    return readWaterfall(null)
  }
}

export const INPUT_FORMAT_KEY = "fathom.inputFormat"

/** Receiver audio, or stereo I/Q from an SDR sound card, and whether I and Q are swapped. */
export function savedInputFormat(): { iq: boolean; swap: boolean } {
  try {
    const parsed = JSON.parse(localStorage.getItem(INPUT_FORMAT_KEY) ?? "{}") as { iq?: unknown; swap?: unknown }
    return { iq: parsed.iq === true, swap: parsed.swap === true }
  } catch {
    return { iq: false, swap: false }
  }
}

export function savedPrefs(): Prefs {
  try {
    return readPrefs(localStorage.getItem(PREFS_KEY), hasTauri())
  } catch {
    return readPrefs(null, hasTauri())
  }
}

export function savedText(key: string) {
  try {
    return localStorage.getItem(key)
  } catch {
    return null
  }
}

export function savedMonitor() {
  try {
    return readMonitor(localStorage.getItem(MONITOR_KEY))
  } catch {
    return readMonitor(null)
  }
}

// Versioned so an earlier saved default (300–1200 Hz) is not carried over: the
// decoder should copy the whole passband unless told otherwise.
export const BAND_KEY = "fathom.decodeBand.v2"
/** Default decode band: everything the receiver passes. */
const DEFAULT_BAND = { low: 0, high: 0 }

export function readBand(): { low: number; high: number } {
  try {
    const parsed = JSON.parse(localStorage.getItem(BAND_KEY) ?? "null") as { low?: unknown; high?: unknown } | null
    const low = typeof parsed?.low === "number" && parsed.low >= 0 ? parsed.low : DEFAULT_BAND.low
    const high = typeof parsed?.high === "number" && parsed.high >= 0 ? parsed.high : DEFAULT_BAND.high
    return { low, high }
  } catch {
    return { ...DEFAULT_BAND }
  }
}
