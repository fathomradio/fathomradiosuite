// The report for support: how the planner is set and what went wrong.
import { reportText, type Known, type Part } from "@fathom/ui/support"
import type { Status } from "./remote.ts"
import type { Settings } from "./settings.ts"

export interface Standing {
  version: string
  settings: Settings
  /** Sources the operator added, satellites read, and passes found, or null before a search. */
  sources: number
  satellites: number
  passes: number | null
  example: boolean
  /** The local app served this page and no longer answers. */
  lost: boolean
  status: Status | null
  /** What the page shows as wrong. */
  problems: readonly string[]
}

/** What tells who and where: the operator's own, and the people they plan with. */
export const own = (s: Settings): string[] => [s.call, s.grid, ...s.partners.flatMap(p => [p.call, p.grid])]

/** A source of the operator's own is not named: its name and address can tell something. */
export function satelliteReport(s: Standing, now: number, engine: string): string {
  const { settings: set, status } = s
  const known: Known = own(set)
  const feeds: Part[] = (status?.feeds ?? []).filter(f => f.on || f.error)
    .map((f, n) => ({ name: f.own || f.local ? `Own source ${n + 1}` : f.name, on: f.on, problem: f.error }))
  const parts: Part[] = [
    ...s.problems.map((problem, n) => ({ name: `Problem ${n + 1}`, problem })),
    ...feeds,
    ...(status ? [{ name: "Announcements sent on", on: status.push.site !== null, problem: status.push.sent.error }] : []),
  ]
  return reportText({
    app: `FathomSatellite ${s.version}`, now, engine, known, parts,
    facts: [
      ["Runs", status ? "in the local app" : s.lost ? "in the local app, which no longer answers" : "as a page"],
      ["Internet", !status ? "not used by the page" : status.offline ? "switched off in the app" : "allowed"],
      ["Sources", `${s.sources}${s.example ? ", and the example is shown" : ""}`], ["Satellites", `${s.satellites}`],
      ["Passes found", s.passes === null ? "no search yet" : `${s.passes}`], ["Search", `${set.hours} hours, peak from ${set.minPeak}°`],
      ["Place", set.grid.trim() ? "set" : "not set"], ["Clock", set.clockS === null ? "not said how exact" : `within ${set.clockS} s`],
      ["Pass followed", status?.follow.phase ?? "none"],
    ],
  })
}
