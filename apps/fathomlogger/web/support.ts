// A report for someone who helps with a problem. It says how the app is set
// and what went wrong, and nothing about who the operator is or whom they work.

import { reportText, type Known, type Part } from "@fathom/ui/support"

export type AppFacts = { version: string; os: string; arch: string; contacts: number; path: string }
/** Counts say how big the log is, not how it grows from day to day. */
export const about = (n: number) => (n < 100 ? "under 100" : `about ${Number(n.toPrecision(1)).toLocaleString("en-US")}`)

export function supportReport(o: {
  now: number
  facts: AppFacts
  engine: string
  offline: boolean
  station: boolean
  radio: string
  parts: readonly Part[]
  known: Known
}): string {
  return reportText({
    app: `FathomLogger ${o.facts.version} on ${o.facts.os} ${o.facts.arch}`, now: o.now, engine: o.engine, parts: o.parts, known: o.known,
    facts: [
      ["Log", `${about(o.facts.contacts)} contacts`],
      ["Internet", o.offline ? "switched off in the app" : "allowed"],
      ["Station program", o.station ? "connected" : "not connected"],
      ["Radio", o.radio],
    ],
  })
}
