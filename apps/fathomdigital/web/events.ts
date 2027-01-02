// What changed at this computer's station, for the list over the waterfall.

import type { StationEvent } from "./api.ts"

const APPS: Record<string, string> = {
  fathom_cw: "FathomCW", fathom_digital: "FathomDigital", fathom_modem: "FathomModem", fathom_logger: "FathomLogger",
  fathom_satellite: "FathomSatellite", fathom_sdr: "FathomSDR", plugin: "A plugin", station: "The station",
}

const WORDS: Record<string, (who: string, name: string) => string> = {
  app_joined: (who) => `${who} connected`,
  app_left: (who) => `${who} closed`,
  radio_lost: () => "The radio is not responding",
  radio_back: () => "The radio is responding",
  transmit_began: (who) => `${who} is using the transmitter`,
  transmit_ended: (who) => `${who} released the transmitter`,
  watchdog: () => "The time limit ended a transmission",
  transmit_stopped: () => "Transmitting was stopped at the station",
  transmit_allowed: () => "Apps may transmit again",
  decoder_found: (who) => `${who} was heard`,
  decoder_gone: (who) => `${who} closed`,
  audio_fault: () => "The station's audio failed",
  clock_lost: () => "The clock reference is too old",
  clock_back: () => "The clock reference is available",
  copies_failed: (who) => `Copies for ${who} cannot be sent`,
  tracking_began: (who) => `${who} is tracking a target`,
  tracking_ended: (who) => `${who} stopped tracking`,
  radio_in_the_way: (_, why) => `Did not transmit: ${why}`,
  antenna_turns: () => "The antenna is turning",
  antenna_stopped: () => "The antenna stopped",
  activity: (who, line) => `${who}: ${line}`,
  activity_failed: (who, line) => `${who}: ${line}`,
}

const BAD = ["radio_in_the_way", "radio_lost", "watchdog", "transmit_stopped", "audio_fault", "clock_lost", "copies_failed", "activity_failed"]
/** What takes back a problem. */
const MENDS: Record<string, string> = { radio_lost: "radio_back", clock_lost: "clock_back", transmit_stopped: "transmit_allowed" }

export const isBad = (e: StationEvent) => BAD.includes(e.kind)

export function eventText({ kind, peer, name }: StationEvent): string {
  const who = (peer && APPS[peer]) || name || "An app"
  return WORDS[kind]?.(who, name) ?? "Something changed"
}

/** When the list is over the waterfall. */
export const EVENT_SHOWS = { off: "Never", problems: "After a problem", on: "Always" } as const
export type EventShow = keyof typeof EVENT_SHOWS

/** The newest lines to show, or none. `closedMs` is when the operator closed the list, and what came before it stays closed. */
export function eventsShown(events: StationEvent[], show: EventShow, closedMs: number): StationEvent[] {
  if (show === "off") return []
  const open = show === "on" || events.some((e, n) => isBad(e) && e.at_ms > closedMs && !events.slice(0, n).some((later) => later.kind === MENDS[e.kind]))
  return open ? events.slice(0, 6) : []
}
