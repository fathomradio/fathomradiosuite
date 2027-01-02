// Following a pass with the station's receiver and rotator, and the contact made on it. No DOM and no clock here.
import { isFuncube, middle, type Band, type Kind, type Transmitter } from "./transmitters.ts"

export interface Follow {
  phase: "idle" | "asking" | "waiting" | "following" | "over"
  satellite: number | null
  target: string
  dialHz: number | null
  /** What is heard there, at the satellite, Hz. */
  downlinkHz: number | null
  /** What the radio transmits on when the operator keys it, Hz. */
  uplinkDialHz: number | null
  /** How far the operator has turned that, Hz. */
  uplinkOffsetHz: number
  /** The spot in use has no uplink. */
  noUplink: boolean
  antenna: [azimuth: number, elevation: number] | null
  recording: Recorded | null
  note: string
  until: number | null
}
export interface WantedUplink {
  band: Band
  inverting: boolean
  mode: string | null
  toneHz: number | null
  once: boolean
}
export interface Recorded {
  file: string
  seconds: number
  /** Silence while the station transmitted. */
  mutedS: number
  /** Silence for sound that never arrived. */
  lostS: number
  /** What an FM recording holds once it is over: `noise`, `silence`, `something`, or empty when not judged. */
  holds: string
  running: boolean
  error: string
}
export interface WantedRecording {
  /** A sound input, or null for the receive stream. */
  input: string | null
  muteKeyed: boolean
  decoder: string
  /** Put a recording of nothing but noise into its own folder. */
  noiseAside: boolean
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
  listenOffsetHz: number
  uplink: WantedUplink | null
  /** How much lower the radio is than what is on the air, Hz: receiving and transmitting. */
  converter: readonly [number, number]
  rotator: boolean
  clockS: number | null
  record: WantedRecording | null
  /** FathomDigital's name for the mode that reads it. */
  decoder: string | null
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
/** FT8 and FT4 are sent and heard in upper sideband everywhere. */
const ft = (t: Transmitter) => /\bFT[48]\b/i.test(`${t.mode} ${t.description}`)
/** The radio's mode for a transmitter, or an empty string to leave it. */
export const modeFor = (t: Transmitter | undefined) => t ? ft(t) && t.kind === "digital" || isFuncube(t) ? "USB" : MODES[t.kind] ?? "" : ""

/** Modes by the names radios are set with. The data ones take their audio from a computer. */
export const RADIO_MODES: Record<string, string> = { USB: "USB", LSB: "LSB", CW: "CW", FM: "FM", PKTUSB: "USB, data", PKTLSB: "LSB, data", PKTFM: "FM, data" }
const OTHER_SIDE: Record<string, string> = { USB: "LSB", LSB: "USB", PKTUSB: "PKTLSB", PKTLSB: "PKTUSB" }
/** What to send in to be heard in `down`. An inverting transponder swaps the sidebands. */
export const uplinkModeFor = (t: Transmitter | undefined, down: string) => t?.inverting && t.kind === "linear" ? OTHER_SIDE[down] ?? down : down

/** A CW beacon is heard as a tone this far from the dial in a sideband mode, Hz. In CW the radio does it by itself. */
export const BEACON_HZ = 600
/** The middle of BPSK telemetry belongs here in the audio, Hz. */
export const TELEMETRY_HZ = 1500
export const listenOffset = (t: Transmitter | undefined, mode: string) =>
  !t ? 0 : (mode.endsWith("USB") ? -1 : mode.endsWith("LSB") ? 1 : 0) * (t.kind === "cw" ? BEACON_HZ : isFuncube(t) ? TELEMETRY_HZ : 0) || 0

/** Whether the station can set the uplink of this transmitter, and why not. */
export function noUplink(t: Transmitter | undefined): string {
  if (!t?.uplink) return "It has no published uplink."
  if (!t.amateur) return "Its uplink is not in the amateur service."
  if (t.unconfirmed) return "Its uplink is not confirmed."
  if (t.uplink[0] !== t.uplink[1] && (!t.downlink || Math.round(t.uplink[1] - t.uplink[0]) !== Math.round(t.downlink[1] - t.downlink[0]))) return "Its uplink and downlink are not published as equally wide."
  return ""
}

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
/** How the recording stands. Empty without one. */
export function recorded(r: Recorded | null): string {
  if (!r) return ""
  const s = (x: number) => `${Math.round(x)} s`
  const quiet = [r.mutedS >= 0.5 ? `${s(r.mutedS)} silent while you transmitted` : "", r.lostS >= 0.5 ? `${s(r.lostS)} lost` : ""].filter(Boolean).join(", ")
  const long = r.file && `${s(r.seconds)}${quiet && ` (${quiet})`}`
  if (r.running) return r.file ? `Recording: ${long}.` : "Recording is starting."
  const holds = { noise: "It seems to hold only noise.", silence: "It is silent. Check the audio input." }[r.holds] ?? ""
  return [r.file && `Recorded ${long} in ${r.file}.`, holds, r.error].filter(Boolean).join(" ")
}

/** How it stands, in a sentence or two. */
export function follows(f: Follow): string {
  const turned = Math.round(f.uplinkOffsetHz)
  const up = f.noUplink ? "no matching uplink" : f.uplinkDialHz === null ? "" : `transmits on ${mhz(f.uplinkDialHz)} MHz${turned ? `, ${Math.abs(turned)} Hz ${turned > 0 ? "above" : "below"} the calculated frequency` : ""}`
  const at = [f.dialHz === null ? "" : `dial ${mhz(f.dialHz)} MHz`, up, f.antenna ? `antenna ${Math.round(f.antenna[0])}°, ${Math.round(f.antenna[1])}° elevation` : ""].filter(Boolean).join(", ")
  switch (f.phase) {
    case "idle": return ""
    case "asking": return `Press Allow on the Station page to track ${f.target}. Nothing moves before that.`
    case "waiting": return `Ready to track ${f.target} when it rises${at && `: ${at}`}.`
    case "following": return `Tracking ${f.target}${at && `: ${at}`}.`
    case "over": return `${f.target} is no longer tracked. ${f.note}`
  }
}
