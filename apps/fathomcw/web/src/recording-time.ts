// Spot times for a recording: where in the file the call was last copied,
// as minutes and seconds, in place of the time of day it was decoded.

import type { Channel, Spot } from "./types"

/** Seconds as "mm:ss", or "h:mm:ss" past an hour. */
export function fileClock(seconds: number): string {
  const whole = Math.max(0, Math.floor(seconds))
  const h = Math.floor(whole / 3600)
  const m = Math.floor((whole % 3600) / 60)
  const s = whole % 60
  const mmss = `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`
  return h > 0 ? `${h}:${mmss}` : mmss
}

/** Seconds into the recording where `spot`'s call was last copied, or null when the copy has no times. */
export function spotFileSeconds(spot: Spot, channels: Channel[]): number | null {
  const channel =
    channels.find((ch) => ch.frequencyHz === spot.frequencyHz && ch.callsigns.includes(spot.callsign)) ??
    channels.find((ch) => Math.abs(ch.frequencyHz - spot.frequencyHz) < 1)
  const chars = channel?.chars
  if (!chars?.length) return null
  const text = chars.map((timed) => timed.ch).join("")
  const at = text.lastIndexOf(spot.callsign)
  if (at < 0) return null
  const time = chars[at].timeSec
  return Number.isFinite(time) ? time : null
}

/** A recording's spots with the file time ("03:12") as their time, or "rec" when it is unknown. */
export function withFileTimes(spots: Spot[], channels: Channel[]): Spot[] {
  return spots.map((spot) => {
    const seconds = spotFileSeconds(spot, channels)
    return { ...spot, timeUtc: seconds === null ? "rec" : fileClock(seconds) }
  })
}
