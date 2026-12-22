// The call aids beside the entry line: what the window offers from the
// check-partial list and call history. The operator always chooses.

import type { CallAids, ContestSetup, CountryFile, CountryHint, HistoryHint } from "./api.ts"

export const SCP_KEY = "fathomlogger.files.checkPartial"
export const HISTORY_KEY = "fathomlogger.files.callHistory"
export const COUNTRIES_KEY = "fathomlogger.files.countries"

export const NO_AIDS: CallAids = { matches: [], neighbours: [], history: null, country: null, mobile: null }

/**
 * The exchange to suggest for the received field: what the station sent
 * last time, else the value the contest's multiplier reads.
 */
export function expectedExchange(hint: HistoryHint | null, contest: ContestSetup | null): string | null {
  if (!hint) return null
  if (hint.exchange) return hint.exchange
  if (contest?.multiplier === "grid") return hint.grid
  return hint.state ?? hint.grid
}

/** `Avery · NH · FN31 · zone 5`, the parts there are. */
export function historyLine(hint: HistoryHint): string {
  return [hint.name, hint.state, hint.grid, hint.zone === null ? null : `zone ${hint.zone}`, hint.exchange]
    .filter(Boolean)
    .join(" · ")
}

/** `Canada (VE) · NA · CQ 4 · ITU 9`. */
export function countryLine(c: CountryHint): string {
  return [`${c.entity} (${c.prefix})`, c.continent, `CQ ${c.cqZone}`, `ITU ${c.ituZone}`].join(" · ")
}

/** `new entity and zone`, or empty when the log has both. */
export function countryNews(c: CountryHint): string {
  const news = [c.newEntity && "entity", c.newZone && "zone"].filter(Boolean)
  return news.length ? `new ${news.join(" and ")}` : ""
}

/** How the settings drawer describes the country file. */
export function countryFileNote(path: string | null, file: CountryFile | null): string {
  if (!path) return "None chosen"
  const name = path.split(/[\\/]/).pop()
  if (!file) return `${name} (not read)`
  return `${name}: ${file.prefixes} prefixes${file.numbers ? "" : ". No DXCC numbers, so zones only. Choose cty.csv for entities"}`
}

/** How the settings drawer describes a loaded file. */
export function fileNote(path: string | null, count: number | null | undefined): string {
  if (!path) return "None chosen"
  const name = path.split(/[\\/]/).pop()
  return count === undefined || count === null ? `${name} (not read)` : `${name}: ${count} calls`
}
