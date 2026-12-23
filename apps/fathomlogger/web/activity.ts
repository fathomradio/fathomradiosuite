/** What came of asking for reception reports, in words. */
export function fetchedText(call: string, side: "by" | "of", got: { reports: number; oldestMs: number }): string {
  if (got.reports === 0) return side === "by" ? `PSK Reporter gave no reports from ${call}.` : `PSK Reporter gave no reports of ${call}.`
  const n = `${got.reports} ${got.reports === 1 ? "report" : "reports"}`
  return `Took in ${n} ${side === "by" ? `from ${call}` : `of ${call}`}, the oldest from ${new Date(got.oldestMs).toISOString().slice(0, 16).replace("T", " ").replace(/:(?=\d\d$)/, "")} UTC. The log is unchanged.`
}

/** What a row is, in a word. */
export const kindOf = (r: { contact: number | null; happened: string | null }) =>
  r.contact !== null ? "Contact" : r.happened ? r.happened[0]!.toUpperCase() + r.happened.slice(1).replaceAll("_", " ") : "Heard"

/** When a station was there, as `2026-12-17 1944–1952`. The day is repeated only when it changed. */
export function stayText(since: string | null, at: string): string {
  if (!since) return at
  return `${since}–${since.slice(0, 10) === at.slice(0, 10) ? at.slice(11) : at}`
}

/** The call PSK Reporter is asked about by itself, or empty. Off unless switched on. */
export const RECEPTION_KEY = "fathomlogger.reception.call"
export const RECEPTION_EVERY_MS = 30 * 60_000
