// Where working a spot goes: the station's radio, then another program's, then
// a decoder program, and otherwise only the entry line. It says why.

import { bandOf } from "./bandmap.ts"
import type { BusView, Decoder, SpotRow } from "./bus.ts"

export type Destination =
  | { to: "radio" | "program"; name: string }
  | { to: "decoder"; name: string; program: string }
  /** Nothing can be tuned, and why each one cannot. */
  | { to: "line"; why: string[] }
  /** Nothing is done at all. */
  | { to: "none"; why: string[] }

/** The audio a decoder hears above its dial. */
const WIDE_HZ = 5_000

/** Why a decoder program cannot take the spot, or null when it can. */
export function decoderProblem(d: Decoder, s: Pick<SpotRow, "band" | "mode" | "freqHz">, fills: boolean): string | null {
  const there = [d.dialHz > 0 ? bandOf(d.dialHz) : null, d.mode].filter(Boolean).join(" ")
  if (d.mode.toUpperCase() !== s.mode.toUpperCase() || bandOf(d.dialHz) !== s.band) return `${d.program} is on ${there || "no known band"}`
  if (s.freqHz < d.dialHz || s.freqHz > d.dialHz + WIDE_HZ) return `${d.program} listens elsewhere on ${s.band}`
  if (d.transmitting || d.txEnabled) return `${d.program} is set to transmit`
  return fills ? null : "The station is too old to fill in a decoder"
}

/** What Ctrl+Enter does with a spot. `held` is why the entry line must not change, or empty. */
export function destinationOf(s: Pick<SpotRow, "band" | "mode" | "freqHz">, bus: Pick<BusView, "connected" | "owner" | "holder" | "decoders" | "fills">, held = ""): Destination {
  if (held) return { to: "none", why: [held] }
  if (bus.connected && bus.owner) return { to: "radio", name: "the radio" }
  const why = [bus.connected ? "The station has no radio" : "The station is not running"]
  const h = bus.holder
  if (h) {
    if (h.connected && h.radio && h.tune) return { to: "program", name: h.name }
    why.push(!h.connected ? `${h.name} is not connected` : !h.radio ? `${h.name} has no radio` : `${h.name} may not be tuned from here`)
  }
  for (const d of bus.decoders ?? []) {
    const problem = decoderProblem(d, s, bus.fills === true)
    if (!problem) return { to: "decoder", name: d.program, program: d.program }
    why.push(problem)
  }
  return { to: "line", why }
}

/** `Ctrl+Enter tunes the radio to K1ABC, 14.025 CW`. */
export function destinationText(d: Destination, s: Pick<SpotRow, "call" | "mhz" | "mode">): string {
  const target = `${s.call}, ${s.mhz}${s.mode ? ` ${s.mode}` : ""}`
  switch (d.to) {
    case "radio": return `Ctrl+Enter tunes the radio to ${target}`
    case "program": return `Ctrl+Enter tunes ${d.name}'s radio to ${target}`
    case "decoder": return `Ctrl+Enter fills ${s.call} in at ${d.name}. You start it there`
    case "line": return `Ctrl+Enter only copies ${target}. ${d.why.join(". ")}`
    case "none": return `${s.call} cannot be worked now. ${d.why.join(". ")}`
  }
}
