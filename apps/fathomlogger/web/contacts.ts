// Small rules for the contact form: which field a refusal names, and what the
// status line says after a delete or restore.

import type { ContactEdit, Edited, Row } from "./api.ts"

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
  ["comment", "Comment"],
]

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
