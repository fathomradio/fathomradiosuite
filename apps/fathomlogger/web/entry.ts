// The entry line's fields and the small rules the page applies before the
// logbook checks them. The logbook decides validity and dupes; these only
// shape what the operator typed.

import { draftRef, type Activation } from "./activations.ts"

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
 * A typed frequency in hertz. Accepts MHz (`14.025`) or kHz (`14025`),
 * told apart by size, as loggers usually do. `1296` is 23 cm, since no
 * amateur band lies at 1.24 to 1.3 MHz. Empty or unreadable is null.
 */
export function parseFrequency(text: string): number | null {
  const value = Number(text.trim().replace(",", "."))
  if (!text.trim() || !Number.isFinite(value) || value <= 0) return null
  const hz = value < 1000 || (value >= 1240 && value <= 1300) ? value * 1_000_000 : value * 1000
  return Math.round(hz)
}

/** Hertz as MHz for the frequency field: `14.025`, `7.0305`. */
export function formatFrequency(hz: number | null): string {
  if (hz === null) return ""
  return (hz / 1_000_000).toFixed(6).replace(/0+$/, "").replace(/\.$/, "")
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
