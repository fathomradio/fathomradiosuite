// The entry line's fields and the small rules the page applies before the
// logbook checks them. The logbook decides validity and dupes; these only
// shape what the operator typed.

import { draftRef, type Activation } from "./activations.ts"
import { bandOf } from "./bandmap.ts"

export type EntryFields = {
  grid?: string
  call: string
  rstSent: string
  rstRcvd: string
  exchangeSent: string
  exchangeRcvd: string
  comment: string
  theirRef: string
  myRef: string
  freqHz: number | null
  mode: string
  /** Who made the contact, when a parked draft belongs to someone else. */
  operator?: string
  /** Set while contacts go through a satellite. `freqHz` is then the uplink. */
  satellite?: string
  /** The satellite's downlink. */
  downHz?: number | null
  /** When it began and ended, if not when it is logged. Milliseconds since 1970. */
  startMs?: number
  endMs?: number | null
  /** The band, when the frequency is not known. */
  band?: string
  submode?: string
}

/** Tab order of the entry line, as the UI spec lists it. */
export const TAB_ORDER = [
  "call",
  "rstSent",
  "rstRcvd",
  "exchangeSent",
  "exchangeRcvd",
  "comment",
  "theirRef",
  "myRef",
] as const

export type EntryField = (typeof TAB_ORDER)[number]

/** The report a mode starts with: 599 for CW and digital, 59 for phone. */
export function defaultReport(mode: string): string {
  const m = mode.trim().toUpperCase()
  return ["SSB", "AM", "FM", "USB", "LSB", "DIGITALVOICE"].includes(m) ? "59" : "599"
}

/** A fresh line for the next contact. Frequency, mode and satellite carry over. */
export function nextLine(previous: Pick<EntryFields, "freqHz" | "mode" | "myRef" | "satellite" | "downHz">): EntryFields {
  const report = defaultReport(previous.mode)
  return {
    call: "",
    rstSent: report,
    rstRcvd: report,
    exchangeSent: "",
    exchangeRcvd: "",
    comment: "",
    theirRef: "",
    myRef: previous.myRef,
    freqHz: previous.freqHz,
    mode: previous.mode,
    ...(previous.satellite === undefined ? {} : { satellite: previous.satellite, downHz: previous.downHz ?? null }),
  }
}

/**
 * A typed frequency in hertz. Accepts MHz (`14.025`), kHz (`14025`) or, with
 * a `G`, GHz (`10.368G`). MHz and kHz are told apart by size, as loggers
 * usually do. `1296` is 23 cm and `10368` is 3 cm, since no amateur band lies
 * at that many kHz. Empty or unreadable is null.
 */
export function parseFrequency(text: string): number | null {
  const typed = text.trim().replace(",", ".")
  const giga = /g$/i.test(typed)
  const value = Number(giga ? typed.slice(0, -1) : typed)
  if (!typed || !Number.isFinite(value) || value <= 0) return null
  if (giga) return Math.round(value * 1_000_000_000)
  const mega = value < 1000 || (!bandOf(value * 1000) && value >= 1240 && !!bandOf(value * 1_000_000))
  return Math.round(value * (mega ? 1_000_000 : 1000))
}

/** Hertz as MHz for the frequency field: `14.025`, `7.0305`. In GHz where MHz would read as kHz. */
export function formatFrequency(hz: number | null): string {
  if (hz === null) return ""
  const plain = (n: number, places: number) => n.toFixed(places).replace(/0+$/, "").replace(/\.$/, "")
  const text = plain(hz / 1_000_000, 6)
  return hz >= 1_000_000_000 && parseFrequency(text) !== hz ? `${plain(hz / 1_000_000_000, 9)}G` : text
}

/** At least three decimals, so that the frequencies of a list line up. */
export function evenMhz(text: string): string {
  if (!/^\d+(\.\d*)?$/.test(text)) return text
  const [whole, part = ""] = text.split(".")
  return `${whole}.${part.padEnd(3, "0")}`
}

/** Calls are typed in upper case; references too. */
export function normalize(field: EntryField, value: string): string {
  return field === "call" || field === "theirRef" || field === "myRef" ? value.toUpperCase() : value
}

/** True when keyboard focus is in a text field, where shortcut letters type. */
export function typingIn(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false
  return target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName)
}

/** `HH:MM:SS` UTC for the top bar clock. */
export function utcClock(date: Date): string {
  return date.toISOString().slice(11, 19)
}

/** A spot starts a new contact only on an empty line. A park or summit
 * reference is filled in for review. Never copy other public text into a log or infer a mode from the previous contact. */
export function spotDraft(line: EntryFields, spot: Pick<EntryFields, "call" | "freqHz" | "mode"> & { activations?: Activation[] }): EntryFields | null {
  if (hasEntry(line)) return null
  return { ...nextLine({ freqHz: spot.freqHz, mode: spot.mode, myRef: line.myRef }), call: spot.call, theirRef: draftRef(spot.activations ?? []) }
}

export function hasEntry(line: EntryFields): boolean {
  const blank = nextLine(line)
  return TAB_ORDER.some(field => line[field] !== blank[field])
}

/** Adapt the suggested reports when the mode changes, preserving edits. */
export function changeMode(line: EntryFields, mode: string): EntryFields {
  const previous = defaultReport(line.mode)
  const update = (report: string) => report === previous ? defaultReport(mode) : report
  // A submode belongs to its mode.
  const { submode, ...rest } = line
  return { ...rest, ...(submode && mode === line.mode && { submode }), mode, rstSent: update(line.rstSent), rstRcvd: update(line.rstRcvd) }
}
