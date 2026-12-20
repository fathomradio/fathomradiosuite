// The call aids beside the entry line: what the window offers from the
// check-partial list and call history. The operator always chooses.

import type { CallAids, ContestSetup, HistoryHint } from "./api.ts"

export const SCP_KEY = "fathomlogger.files.checkPartial"
export const HISTORY_KEY = "fathomlogger.files.callHistory"

export const NO_AIDS: CallAids = { matches: [], neighbours: [], history: null }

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

/** How the settings drawer describes a loaded file. */
export function fileNote(path: string | null, count: number | null | undefined): string {
  if (!path) return "None chosen"
  const name = path.split(/[\\/]/).pop()
  return count === undefined || count === null ? `${name} (not read)` : `${name}: ${count} calls`
}
