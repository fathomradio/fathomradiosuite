// The entry line's fields and the small rules the page applies before the
// logbook checks them. The logbook decides validity and dupes; these only
// shape what the operator typed.

export type EntryFields = {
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

/** A fresh line for the next contact. Frequency and mode carry over. */
export function nextLine(previous: Pick<EntryFields, "freqHz" | "mode" | "myRef">): EntryFields {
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
  }
}

/**
 * A typed frequency in hertz. Accepts MHz (`14.025`) or kHz (`14025`),
 * told apart by size, as loggers usually do. Empty or unreadable is null.
 */
export function parseFrequency(text: string): number | null {
  const value = Number(text.trim().replace(",", "."))
  if (!text.trim() || !Number.isFinite(value) || value <= 0) return null
  const hz = value < 1000 ? value * 1_000_000 : value * 1000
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
