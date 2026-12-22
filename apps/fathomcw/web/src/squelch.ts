// Live squelch: which decoder channels the copy pane and waterfall labels show.
//
// On an empty band the decoder still follows noise peaks and prints letters
// from them at about 0 dB SNR. A channel is shown once its SNR has reached the
// squelch on OPEN_AFTER decode passes in a row, and stays shown until it falls
// HOLD_DB below the squelch, so a real signal in a fade does not flicker.

import type { Channel } from "./types"

/** Default live squelch in dB. Noise channels read 0 to 2 dB; copyable CW reads 4 dB and up. */
export const DEFAULT_SQUELCH_DB = 3
/** Decode passes in a row at or above the squelch before a channel opens. */
export const OPEN_AFTER = 2
/** An open channel closes this far below the squelch. */
export const HOLD_DB = 3

export type SquelchState = Map<number, { hits: number; open: boolean }>

export type SquelchResult = {
  shown: Channel[]
  /** Channels the decoder reported, open or not. */
  heard: number
}

/** Updates `state` in place for one decode pass and returns the channels to show. 0 dB turns the squelch off. */
export function squelchChannels(channels: Channel[], squelchDb: number, state: SquelchState): SquelchResult {
  if (!(squelchDb > 0)) {
    state.clear()
    return { shown: channels, heard: channels.length }
  }
  const live = new Set<number>()
  const shown: Channel[] = []
  for (const channel of channels) {
    live.add(channel.id)
    const prior = state.get(channel.id) ?? { hits: 0, open: false }
    const snr = Number.isFinite(channel.snrDb) ? channel.snrDb : 0
    let next: { hits: number; open: boolean }
    if (prior.open) {
      next = snr >= squelchDb - HOLD_DB ? prior : { hits: 0, open: false }
    } else {
      const hits = snr >= squelchDb ? prior.hits + 1 : 0
      next = { hits, open: hits >= OPEN_AFTER }
    }
    state.set(channel.id, next)
    if (next.open) shown.push(channel)
  }
  for (const id of [...state.keys()]) if (!live.has(id)) state.delete(id)
  return { shown, heard: channels.length }
}

/** Live decode counters since the input started. */
export type LiveCounters = {
  /** Channels the decoder followed at the last pass. */
  heard: number
  /** Channels above the squelch at the last pass. */
  shown: number
  /** Characters printed for shown channels. */
  chars: number
  /** Spots decoded and not yet confirmed. */
  unconfirmed: number
  levelDbfs: number | null
  /** I/Q input only: image rejection before correction, dB, and whether it is being corrected. */
  iq?: { rejectionDb: number | null; correcting: boolean } | null
  /** Text length last counted per channel. */
  lengths: Map<number, number>
}

/** Adds one decode pass. Text a channel already had is not counted again. */
export function countDecode(counters: LiveCounters, heard: number, shown: Channel[], levelDbfs?: number) {
  counters.heard = heard
  counters.shown = shown.length
  if (typeof levelDbfs === "number" && Number.isFinite(levelDbfs)) counters.levelDbfs = levelDbfs
  const seen = new Map<number, number>()
  for (const channel of shown) {
    const length = channel.text.replace(/\s+/g, "").length
    const before = counters.lengths.get(channel.id) ?? 0
    if (length > before) counters.chars += length - before
    seen.set(channel.id, Math.max(before, length))
  }
  counters.lengths = seen
}
