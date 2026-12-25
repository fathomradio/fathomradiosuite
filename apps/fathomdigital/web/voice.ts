// Digital voice: what is received now, and the overs before it.

import type { Heard } from "./api.ts"

export type Now = Extract<Heard, { type: "voice" }>
export type Over = { startedMs: number; seconds: number; /** The best that was measured. */ snrDb: number; finished: boolean; /** From a recording or the test signals. */ own: boolean }
export type Voice = { now: Now | null; best: number; way: number; overs: Over[]; speaker: { name: string; why: string | null } | null }

export const NO_VOICE: Voice = { now: null, best: -99, way: 0, overs: [], speaker: null }
const KEPT = 50

/** `own` is audio that did not come in now. */
export function hearVoice(v: Voice, heard: Heard, own: boolean): Voice {
  switch (heard.type) {
    case "voice":
      return { ...v, now: heard, best: v.now?.started_ms === heard.started_ms ? Math.max(v.best, heard.snr_db) : heard.snr_db }
    case "voice_over": {
      const over = { startedMs: heard.started_ms, seconds: heard.seconds, snrDb: v.best, finished: heard.finished, own }
      // One without speech was noise.
      return { ...v, now: null, overs: heard.seconds > 0 && v.now ? [over, ...v.overs].slice(0, KEPT) : v.overs }
    }
    case "voice_off":
      return { ...v, way: heard.way }
    case "speaker":
      return { ...v, speaker: { name: heard.name, why: heard.why } }
    case "started": case "away": case "ended":
      return { ...v, now: null, way: 0, speaker: null }
    default:
      return v
  }
}

export const decibels = (db: number) => `${db < 0 ? "−" : ""}${Math.abs(Math.round(db))} dB`

/** One line for the state. */
export function voiceText(v: Voice, running: boolean): string {
  if (!running) return "Receive is off"
  if (v.now) return "Receiving speech"
  if (v.way) return `A signal is about 62.5 Hz too ${v.way > 0 ? "high" : "low"}. Tune the radio to hear it`
  return "Waiting for a signal"
}
