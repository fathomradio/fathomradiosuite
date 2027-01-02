// Two entry lines on one log, one for each radio. One is typed on. The other
// waits beside it with its call, its exchange, its serial number and what it
// was doing, until the operator changes over.
//
// The radio of the logger is "", and another one goes by its name.

import type { BusView } from "./bus.ts"
import { rigDial } from "./bus.ts"
import type { ContestMode } from "./contest-mode.ts"
import { changeMode, type EntryFields } from "./entry.ts"
import { lineMode } from "./tuning.ts"

/** A serial number that belongs to the contact on one line. */
export type Held = { slot: string; n: number } | null

export type WaitingLine = {
  line: EntryFields
  mode: ContestMode
  /** See `nextStep` in contest-mode.ts. */
  told: string | null
  serial: Held
}

/** The bus as the line of `radio` sees it: with that radio's dial and no voice sender, which belongs to the logger's own radio. */
export function busOf(bus: BusView, radio: string): BusView {
  if (!radio) return bus
  const other = bus.radios?.find((r) => r.name === radio)
  return {
    ...bus,
    rig: other && other.freqHz > 0 ? { freqHz: other.freqHz, mode: other.mode, stale: !other.answers } : null,
    // None of these may stand in for a radio that went away.
    contestRig: null, heldRig: null, decoderRig: null, holder: null,
    messages: !!other?.messages,
    voice: null,
  }
}

/** `line` on the dial of its radio, when that is known. */
export function onDial(line: EntryFields, bus: BusView): EntryFields {
  const dial = rigDial(bus)
  return dial ? { ...changeMode(line, lineMode(dial, null)), freqHz: dial.freqHz } : line
}

/** The next serial number, past the one that the other line has given out and not logged. */
export function freeSerial(next: number | null | undefined, slot: string | null, other: Held): number | null | undefined {
  return typeof next === "number" && other?.slot === slot && other.n === next ? next + 1 : next
}

/** What a radio is called on the page. */
export const radioName = (radio: string) => radio || "First radio"
