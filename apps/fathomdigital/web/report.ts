// The report for support: how the app is set and what went wrong.

import { reportText, type Known, type Part } from "@fathom/ui/support"

import app from "../src-tauri/tauri.conf.json" with { type: "json" }
import type { Settings } from "./settings.ts"

export type Standing = {
  settings: Settings
  /** Samples a second, while something is heard. */
  rateHz: number | null
  radio: { connected: boolean; stale: boolean; why: string | null } | null
  /** The last problem that was shown, and those of the parts. */
  problem: string | null
  files: string | null
  mail: string | null
  /** Why a session failed can name a station, so only that it did. */
  winlink: boolean
  /** Why nothing is given to the station. */
  unshared: string | null
  known: Known
}

const SOURCE: Record<string, string> = { device: "a sound device", stream: "a receive stream", named: "a receive stream", test: "test signals" }

/** What a sound device or a folder is called stays out: it can hold a name. */
export function digitalReport(s: Standing, now: number, engine: string): string {
  const { settings: set, radio } = s
  const parts: Part[] = [
    { name: "Receiver", on: set.running, problem: s.problem },
    { name: "Radio", on: set.radio, problem: set.radio ? radio?.why : null },
    { name: "File transfers", on: set.files, problem: s.files },
    { name: "Mail", problem: s.mail },
    { name: "Winlink", problem: s.winlink ? "the last session or request failed" : null },
    { name: "Giving to the station", on: set.share, problem: set.share ? s.unshared : null },
  ]
  return reportText({
    app: `FathomDigital ${app.version}`, now, engine, known: s.known, parts,
    facts: [
      ["Mode", set.mode], ["Source", SOURCE[set.source] ?? set.source], ["Audio", s.rateHz ? `${s.rateHz} Hz` : "none now"], ["Search", set.depth],
      ["Gain", `${set.gainDb} dB`], ["Shown up to", `${set.topHz} Hz`], ["Sends through", set.output ? "a sound output" : "nothing chosen"],
      ["Radio", !radio ? "none" : radio.stale ? "does not answer" : radio.connected ? "answers" : "not connected"],
    ],
  })
}
