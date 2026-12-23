// Following a pass with the station's receiver and rotator, and the contact made on it. No DOM and no clock here.
import { middle, type Band, type Kind, type Transmitter } from "./transmitters.ts"

export interface Follow {
  phase: "idle" | "asking" | "waiting" | "following" | "over"
  satellite: number | null
  target: string
  dialHz: number | null
  /** What is heard there, at the satellite, Hz. */
  downlinkHz: number | null
  antenna: [azimuth: number, elevation: number] | null
  note: string
  until: number | null
}
/** What the local app asks the station to lend. */
export interface WantedPass {
  /** OMM JSON. */
  elements: string
  home: readonly [number, number, number, number]
  start: number
  end: number
  downlinkHz: number | null
  passband: Band | null
  mode: string | null
  rotator: boolean
  clockS: number | null
}
export interface Contact {
  utc: number
  satellite: string
  catalogId: number
  mode: string
  uplinkHz: number
  downlinkHz: number
  station: string
  stationGrid: string
  partner: string
  partnerGrid: string
}

export const active = (f: Follow) => f.phase === "asking" || f.phase === "waiting" || f.phase === "following"

/** The station lends for at most 30 minutes, so it is asked this close to the rise, seconds. */
export const ASK_S = 900

/** The transmitter that a downlink belongs to. */
export const transmitterAt = (list: readonly Transmitter[], hz: number) =>
  list.find(t => t.downlink && middle(t.downlink) === hz) ?? list.find(t => t.downlink && t.downlink[0] <= hz && hz <= t.downlink[1])

const MODES: Partial<Record<Kind, string>> = { fm: "FM", linear: "USB", cw: "CW" }
/** The radio's mode for a transmitter, or an empty string to leave it. */
export const modeFor = (t: Transmitter | undefined) => t ? MODES[t.kind] ?? "" : ""

/** What to send on to come down at `down`, both at the satellite. */
export function uplinkFor(t: Transmitter | undefined, down: number): number | undefined {
  if (!t?.uplink || !t.downlink) return undefined
  const [low, high] = t.uplink
  const at = Math.min(Math.max(down - t.downlink[0], 0), high - low)
  return Math.round(t.inverting ? high - at : low + at)
}

/** A name as it is logged: `OSCAR 7 (AO-7)` is `AO-7`. */
export const loggedName = (name: string) => /\(([A-Z]{1,5}-\d{1,3}[A-Z]?)\)/i.exec(name)?.[1]?.toUpperCase() ?? name.trim().toUpperCase().slice(0, 30)

const mhz = (hz: number) => (hz / 1e6).toFixed(5)
/** How it stands, in a sentence or two. */
export function follows(f: Follow): string {
  const at = [f.dialHz === null ? "" : `dial ${mhz(f.dialHz)} MHz`, f.antenna ? `antenna ${Math.round(f.antenna[0])}°, ${Math.round(f.antenna[1])}° up` : ""].filter(Boolean).join(", ")
  switch (f.phase) {
    case "idle": return ""
    case "asking": return `Allow ${f.target} on the station's panel. Nothing moves before that.`
    case "waiting": return `Ready to follow ${f.target} when it rises${at && `: ${at}`}.`
    case "following": return `Following ${f.target}${at && `: ${at}`}.`
    case "over": return `${f.target} is no longer followed. ${f.note}`
  }
}
