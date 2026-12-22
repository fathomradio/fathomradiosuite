// Small rules for the contact form: which field a refusal names, and what the
// status line says after a delete or restore.

import type { BulkFix, ContactEdit, Corrected, Edited, Row } from "./api.ts"

/** The form's fields in the order Tab visits them, with their labels. */
export const CONTACT_FIELDS: [keyof ContactEdit, string][] = [
  ["call", "Call"],
  ["date", "Date (UTC)"],
  ["time", "Time (UTC)"],
  ["mhz", "MHz"],
  ["band", "Band"],
  ["mode", "Mode"],
  ["rstSent", "Sent"],
  ["rstRcvd", "Rcvd"],
  ["exchangeSent", "Exch sent"],
  ["exchangeRcvd", "Exch rcvd"],
  ["name", "Name"],
  ["grid", "Grid"],
  ["state", "State"],
  ["theirRef", "Their park or summit"],
  ["myRef", "My park or summit"],
  ["satellite", "Satellite"],
  ["mhzRx", "Downlink MHz"],
  ["propagation", "Propagation"],
  ["myGrid", "My grid"],
  ["power", "My power, W"],
  ["myAntenna", "My antenna"],
  ["myRig", "My radio"],
  ["comment", "Comment"],
]

/** The ADIF propagation modes, by what they mean. */
export const PROPAGATION: readonly (readonly [string, string])[] = [
  ["AS", "Aircraft scatter"],
  ["AUR", "Aurora"],
  ["AUE", "Aurora-E"],
  ["BS", "Back scatter"],
  ["ECH", "EchoLink"],
  ["EME", "Earth-Moon-Earth"],
  ["F2", "F2 reflection"],
  ["FAI", "Field aligned irregularities"],
  ["GWAVE", "Ground wave"],
  ["INTERNET", "Internet-assisted"],
  ["ION", "Ionoscatter"],
  ["IRL", "IRLP"],
  ["LOS", "Line of sight"],
  ["MS", "Meteor scatter"],
  ["RPT", "Repeater or transponder"],
  ["RS", "Rain scatter"],
  ["SAT", "Satellite"],
  ["ES", "Sporadic E"],
  ["TEP", "Trans-equatorial"],
  ["TR", "Tropospheric ducting"],
]

/** The choices for a record, with its own value first when ADIF has no such mode. */
export function propagationChoices(stored: string): readonly (readonly [string, string])[] {
  return !stored || PROPAGATION.some(([code]) => code === stored) ? PROPAGATION : [[stored, `${stored}, as recorded`], ...PROPAGATION]
}

export function deletedNote(row: Row): string {
  return `Deleted ${row.call} ${row.date} ${row.time}. Ctrl+Z restores it.`
}

export function restoredNote(row: Row): string {
  return `Restored ${row.call} ${row.date} ${row.time}`
}

export function editedNote(result: Edited): string {
  if (result.kind === "saved") return `Saved ${result.row.call} ${result.row.date} ${result.row.time}`
  if (result.kind === "unchanged") return "Nothing changed"
  return result.problem.message
}

/** The deleted contact Ctrl+Z brings back: the most recent one this session. */
export function undoTarget(stack: number[]): number | null {
  return stack.length ? stack[stack.length - 1] : null
}

export type FixKind = BulkFix["kind"]

/** The corrections the dialog offers, with labels and what the value means. */
export const FIX_KINDS: [FixKind, string, string][] = [
  ["band", "Band", "20M"],
  ["mode", "Mode", "CW"],
  ["stationCall", "Station call", "empty clears it"],
  ["operator", "Operator", "empty clears it"],
  ["myRef", "My park or summit", "US-9998, or empty to clear"],
  ["shiftTime", "Move time by minutes", "60 or -60"],
]

/** The fix the form describes, or why it cannot be one. */
export function fixFrom(kind: FixKind, value: string): BulkFix | string {
  const v = value.trim()
  switch (kind) {
    case "band":
      return v ? { kind, band: v.toUpperCase() } : "Type a band"
    case "mode":
      return v ? { kind, mode: v.toUpperCase() } : "Type a mode"
    case "stationCall":
    case "operator":
      return { kind, call: v.toUpperCase() }
    case "myRef":
      return { kind, reference: v.toUpperCase() }
    case "shiftTime": {
      const minutes = Number(v)
      if (!/^[+-]?\d+$/.test(v) || minutes === 0) return "Type whole minutes, such as 60 or -60"
      return { kind, minutes }
    }
  }
}

export function correctedNote(result: Corrected): string {
  if (result.kind === "refused") return `Nothing changed: ${result.call}: ${result.problem.message}`
  const { changed, unchanged } = result
  const plural = (n: number) => (n === 1 ? "contact" : "contacts")
  if (!changed) return `Nothing changed; ${unchanged} ${plural(unchanged)} already had it`
  return `Corrected ${changed} ${plural(changed)}${unchanged ? `; ${unchanged} already had it` : ""}`
}
