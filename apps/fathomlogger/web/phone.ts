// A contact pinned at the moment it was captured: its times, band, mode and
// submode stay as they are while the radio and the clock go on.

import { bandOf } from "./bandmap.ts"
import { modeGroup } from "./bus.ts"
import { changeMode, type EntryFields } from "./entry.ts"

export const PHONE_MODES = ["SSB", "FM", "AM", "DIGITALVOICE"] as const
/** ADIF's submodes, where a mode has some. */
export const SUBMODES: Record<string, readonly string[]> = {
  SSB: ["USB", "LSB"],
  DIGITALVOICE: ["C4FM", "DMR", "DSTAR", "FREEDV", "M17"],
}

/** By custom, LSB below 10 MHz and USB above and on 60 m. */
const usualSideband = (freqHz: number) => (freqHz < 10_000_000 && bandOf(freqHz) !== "60M" ? "LSB" : "USB")

/**
 * The line as a phone contact that starts at `now`, on the radio's frequency.
 * A radio in another mode gives only its frequency.
 */
export function capturePhone(line: EntryFields, dial: { freqHz: number; mode: string } | null, now: number): EntryFields {
  const freqHz = dial?.freqHz ?? line.freqHz
  const said = (dial?.mode ?? line.mode).toUpperCase()
  const phone = modeGroup(said) === "Phone"
  const mode = phone && (PHONE_MODES as readonly string[]).includes(said) ? said : said === "WFM" ? "FM" : "SSB"
  const submode = said === "USB" || said === "LSB" ? said : mode === "SSB" && freqHz ? usualSideband(freqHz) : undefined
  return { ...changeMode(line, mode), freqHz, startMs: now, ...(submode && { submode }) }
}

/** The line on another band. A frequency elsewhere is no longer right. */
export function onOtherBand(line: EntryFields, band: string): EntryFields {
  if (bandOf(line.freqHz) === band) return line
  return { ...line, freqHz: null, band: band || undefined }
}

const two = (n: number) => String(n).padStart(2, "0")

/** For a date and time box, which has no zone of its own and leaves out seconds that are zero. */
export function toBox(ms: number, local: boolean): string {
  return wholeBox(ms, local).replace(/(T\d\d:\d\d):00$/, "$1")
}

function wholeBox(ms: number, local: boolean): string {
  if (!local) return new Date(ms).toISOString().slice(0, 19)
  const d = new Date(ms)
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}T${two(d.getHours())}:${two(d.getMinutes())}:${two(d.getSeconds())}`
}

/** What is in the box, or null while it is not a whole time. */
export function fromBox(text: string, local: boolean): number | null {
  if (!/^\d{4}-\d\d-\d\dT\d\d:\d\d/.test(text)) return null
  const ms = Date.parse(local ? text : `${text}Z`)
  return Number.isFinite(ms) ? ms : null
}
