// What to ask of the radio for a spot, and when the entry line may trust it.

import type { SpotRow } from "./bus.ts"
import { modeGroup } from "./bus.ts"

/** Modes a radio has under the same name. */
const OWN = ["CW", "CWR", "USB", "LSB", "AM", "FM", "WFM", "RTTY", "RTTYR", "PKTUSB", "PKTLSB"]

/**
 * The dial and the radio's mode for a spot. A decoded signal is where the dial
 * was plus its audio frequency, so the dial goes back to where it was heard.
 */
export function radioTarget(spot: Pick<SpotRow, "freqHz" | "mode" | "decode">): { freqHz: number; mode: string | null } {
  const mode = spot.mode.trim().toUpperCase()
  const freqHz = spot.freqHz - (spot.decode?.audioHz ?? 0)
  if (!mode || OWN.includes(mode)) return { freqHz, mode: mode || null }
  if (modeGroup(mode) === "CW") return { freqHz, mode: "CW" }
  // Voice is on the lower sideband below 10 MHz, except near 5 MHz.
  if (modeGroup(mode) === "Phone") return { freqHz, mode: mode !== "SSB" && mode !== "PHONE" ? null : freqHz >= 10_000_000 || Math.floor(freqHz / 1_000_000) === 5 ? "USB" : "LSB" }
  return { freqHz, mode: "PKTUSB" }
}

/** A radio's name for digital audio, which says nothing about the mode of a contact. */
export const isDataMode = (mode: string) => /^PKT[UL]SB$|^(DATA|DIG)(-?[UL])?$|^[UL]SB-D\d?$/.test(mode.trim().toUpperCase())

/** A spot the radio was asked to tune to. */
export type Asked = { call: string; mode: string; from: number | null; to: number; at: number }

/** How long a radio may take to get there and be read again. */
export const TUNE_MS = 5000

const NEAR_HZ = 100

/** Whether the dial in the entry line is still the one from before the radio was asked. */
export function stillTuning(asked: Asked | null, dial: { freqHz: number } | null, now: number): boolean {
  if (!asked || !dial || now - asked.at >= TUNE_MS || asked.from === null) return false
  return dial.freqHz === asked.from && Math.abs(asked.from - asked.to) > NEAR_HZ
}

/** The mode for the entry line: the spot's, while the radio is where that spot put it in a data mode. */
export function lineMode(dial: { freqHz: number; mode: string }, asked: Asked | null): string {
  const there = asked && Math.abs(dial.freqHz - asked.to) <= NEAR_HZ
  return there && asked.mode && isDataMode(dial.mode) ? asked.mode.toUpperCase() : dial.mode
}
