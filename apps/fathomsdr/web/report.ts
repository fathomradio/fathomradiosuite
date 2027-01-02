// The report for support: what is open, how it is heard and what went wrong.
import { reportText } from "@fathom/ui/support"
import { elapsed, type Info, type Receiver } from "./recording.ts"

export interface Standing {
  version: string
  /** The recording that is open. Its name and its frequencies stay out. */
  open: { info: Info; total: number; made: boolean; live?: boolean } | null
  receivers: readonly Receiver[]
  problem: string
}

export function sdrReport({ version, open, receivers, problem }: Standing, now: number, engine: string): string {
  return reportText({
    app: `FathomSDR ${version}`, now, engine,
    facts: open ? [
      ["Recording", open.live ? "a live receiver" : open.made ? "made-up signals" : "opened from a file"], ["Samples", `${open.info.format}, ${open.info.rate} a second`],
      ["Length", elapsed(open.total, open.info.rate)], ["Parts", `${open.info.segments.length}, ${open.info.segments.filter(s => s.lost && s.start > 0).length} after lost samples`],
      ["Receivers", receivers.length ? receivers.map(r => `${r.mode} ${r.widthHz} Hz${r.muted ? ", muted" : ""}`).join("; ") : "none"],
    ] : [["Recording", "none"]],
    parts: [{ name: "Page", problem }],
  })
}
