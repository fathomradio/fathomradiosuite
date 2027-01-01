// The spot list as the operator's alert script gets it. docs/alert-script.md
// describes it. Change `version` when a script could trip over a change.

import type { AlertFeeds } from "./api.ts"
import type { RosterRow } from "./rules.ts"

export type ScriptView = AlertFeeds & {
  path: string | null
  on: boolean
  /** The newest first. `problem` is empty when it went well. */
  runs: { atMs: number; problem: string }[]
}

export const NO_SCRIPT: ScriptView = { path: null, on: false, cluster: true, suite: true, parks: true, runs: [] }

/** The feeds a spot came from. */
export const feedsOf = (sources: string[]): AlertFeeds => ({ cluster: sources.includes("cluster") || sources.includes("rbn"), suite: sources.includes("suite"), parks: sources.includes("pota") || sources.includes("wwff") })

const mayUse = (view: AlertFeeds, sources: string[]) => {
  const from = feedsOf(sources)
  return ALERT_FEEDS.some(([feed]) => view[feed] && from[feed])
}

export const ALERT_FEEDS = [["cluster", "From clusters and RBN"], ["suite", "From other Fathom apps"], ["parks", "From the park and WWFF sites"]] as const

type Due = { call: string; band: string; mode: string; kind: string; why: string }

/** Every station shown, by call, with the ones that alerted marked. */
export function rosterFor(rows: RosterRow[], due: Due[], at: Date, test = false) {
  // Without a prototype, so no call can be mistaken for something else.
  const stations: Record<string, object[]> = Object.create(null)
  for (const s of rows) {
    const alert = due.find((a) => a.call === s.call && a.band === (s.band ?? "") && a.mode === s.mode)
    ;(stations[s.call] ??= []).push({
      freqHz: s.freqHz, band: s.band, mode: s.mode, heardAt: new Date(s.heardMs).toISOString(), sources: s.sources, spotter: s.reporter, comment: s.comment,
      grid: s.grid ?? null, entity: s.entity ?? null, continent: s.continent ?? null, cqZone: s.cqZone ?? null, ituZone: s.ituZone ?? null, prefix: s.prefix ?? null,
      state: s.state ?? null, homeState: s.homeState ?? null, homeCounties: s.counties ?? [],
      references: s.activations.flatMap((a) => (a.reference ? [{ program: a.program, reference: a.reference, status: a.status }] : [])),
      wanted: s.needs.length > 0 || s.watched.length > 0,
      needs: s.needs, watches: s.watched, workedHere: s.dupe, inLog: s.known === true,
      alert: alert ? { kind: alert.kind, why: alert.why } : null,
    })
  }
  return { format: "fathomlogger-roster", version: 1, at: at.toISOString(), test, alerted: [...new Set(due.map((a) => a.call))], stations }
}

/** The alerts whose feeds may start the script. */
export const forScript = <A extends { sources: string[] }>(due: A[], view: ScriptView): A[] =>
  view.path && view.on ? due.filter((a) => mayUse(view, a.sources)) : []
